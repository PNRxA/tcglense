# Known trade-offs & future work

This is the on-demand detail companion to `CLAUDE.md`. `CLAUDE.md` is the always-loaded
core (kept deliberately slim); this file is the full rationale reference for every deliberate
trade-off, residual edge case, and "why it's built this way" essay that used to live in
`CLAUDE.md`'s "Known trade-offs / future work" section. Read it when you need the *why*
behind a design decision, the exact failure modes a feature tolerates, or the caveats a
production deploy must account for. Grouped for navigability; the content is otherwise
carried over near-verbatim from the audited source, with the sealed-product provider
(TCGCSV) trade-offs added.

**Not yet built:** set-completion progress (per-set completion tracking against the
catalog) is planned but not implemented.

---

## Auth & sessions

- **Token storage:** the refresh token is an `HttpOnly` cookie (not readable by JS)
  and the access token is held in memory only, so an XSS can't exfiltrate the
  long-lived credential. In production set `COOKIE_SECURE=true` (HTTPS) and serve
  web + API same-origin (or configure cross-origin CORS credentials).
- **Atomic rotation:** `/refresh` serializes one user's session mutations, then claims
  the presented token, checks reuse/session generation, creates and links the successor,
  and (when needed) revokes the login family in one transaction. A disconnect or DB
  failure rolls the whole rotation back instead of stranding a revoked predecessor.
  The remaining transport edge case is a fully committed rotation whose `Set-Cookie`
  never reaches the browser; the client reduces that window with `keepalive: true` on
  the refresh POST. The server cannot safely "heal" that state because it is
  indistinguishable from normal predecessor replay while a live successor exists.
- **Concurrent refresh:** reuse detection is lineage-based (a token records its
  successor and login family) so a benign concurrent double-submit does not burn the
  family — only replay of a token whose successor was itself consumed does. Reuse
  revokes that login/device family, never a separately-created session. The client
  single-flights within a tab and uses the Web Locks API where available to serialize
  refresh-cookie mutation across tabs; unsupported browsers retain the server's safe
  concurrent-submit behavior but may need to restore again.
- **Password-reset invalidation:** access and refresh credentials capture a per-user
  session generation. Reset increments it transactionally, invalidates sibling reset
  links, and revokes refresh rows under the same per-user serialization, so an in-flight
  rotation cannot survive the sweep and already-minted access JWTs stop working without
  waiting for their 15-minute expiry. The same transaction also soft-revokes **every
  programmatic `tcgl_` API key** the user holds (`api_key::revoke_all_for_user`): a key
  carries no session generation — it resolves purely on `revoked_at`/`expires_at` — so
  without this, a key an attacker minted while holding a compromised session (key
  creation only needs a live `SessionUser`) would outlive the victim's recovery. Since the
  sweep only sees rows that exist, key creation takes the same per-user lock and re-checks
  the generation, so a create racing the reset either lands before the sweep or is refused.
  Account
  recovery therefore invalidates *all* credential classes together, not just the browser
  session.
- **Account deletion is immediate and hard — no soft delete, no grace period.** Both app stores
  require deletion to be reachable in the app and to really delete. A "deactivated" state would
  put a filter in front of every per-user read, public page and background evaluator, and one
  missed filter is a privacy bug; a grace period needs that state *and* a job that must not
  fail. The cost is that a mistake can't be undone, which is what the retyped password and the
  dialog's wording are for. The other choices:
  - **The password, not an emailed code.** Only an account with a password can hold a session
    (a pending registration has none), so there is no password-less case to design for, and it
    works offline and with no email provider. Someone who forgot it resets it first.
  - **`POST …/delete`, not `DELETE`**, because it needs a body, which intermediaries may drop
    from a `DELETE`.
  - **Explicit deletes over cascades.** Most tables cascade from `users`; the play tables
    don't, and a cascade that a future table forgets fails silently. The cascades stay as the
    backstop for a grandchild (a card into a deck) inserted by a request already in flight.
  - **The deletion gives way, not the other writers.** On Postgres some writers insert a row
    first and lock a second one after (the import); others lock first and insert after (a
    binder placement that adds to the collection). Inserting needs the account row, so whatever
    order the deletion locked things in, it could deadlock with one kind, and Postgres might
    then fail the *import*. Having every write path take the account lock first would fix that
    by serializing an account's ordinary edits for the sake of an event that happens once.
    Instead the deletion takes the account row, waits briefly for anything else, and starts
    over when it can't have it.
  - **Such a request may answer 500.** One that had passed authentication and writes a table
    with a foreign key to `users` fails on that key. Nothing is written, and only the
    account's own owner can be holding it, so it isn't worth a lock on every write path.
  - **What outlives the account:** the display name and cards of a seat at **somebody else's**
    started game (their table's record, the same as a guest's, until that host closes it —
    rewriting names inside another player's log was not worth a second writer of `RoomState`);
    registered OAuth clients (never tied to a user); in-process leftovers keyed by the dead id
    (analytics bodies, rate-limit buckets, the print assistant's spend counters for the day, a
    finished import job) until they expire, readable by nobody (the ids are never reused, so no
    later account inherits a spent budget); what a spoken print already sent to ElevenLabs and
    Anthropic; public pages in a shared cache until their `max-age`; the server's log lines and
    the operator's own backups.
- **Refresh-token pruning:** a background task deletes rows past `expires_at` every
  6h so the table can't grow unbounded; revoked-but-unexpired rows are retained so
  reuse detection still works.
- **Gotcha — `jsonwebtoken`:** v10 needs a crypto provider feature or it panics at
  runtime; this crate pins `default-features = false, features = ["aws_lc_rs"]`,
  sharing rustls's provider and avoiding unused RSA dependencies. Don't enable a
  second provider or drop this one when bumping it.

## Cross-origin access (CORS)

- **Extra origins are opt-in and never get credentials.** The packaged mobile app is this SPA
  loaded from `capacitor://localhost` (iOS) or `https://localhost` (Android), so its API calls
  are cross-origin. `CORS_ALLOWED_ORIGINS` lets it read the REST API, but
  `Access-Control-Allow-Credentials` goes to the Vite dev origin alone. That makes the grant
  safe even though those origins aren't exclusive to our app (any Capacitor app shares them,
  and `https://localhost` is whatever the user runs locally): the only ambient credential is
  the refresh cookie, and without that header a browser discards the answer to any request that
  carried it, so such a page can't turn a visitor's session into an access token. A bearer
  token is not ambient — the page must already hold one, and whoever holds one needs no
  browser. What is left to read anonymously is the public catalog, which `curl` reads too.
  The consequence for the app: it must call with `credentials: 'omit'` (an `include` request
  fails outright) and keep its own credential rather than rely on the cookie.
- **Unset, the headers are the old constant.** Without the setting every response carries the
  dev origin's headers whatever its `Origin`, exactly as before (a browser rejects them for any
  other page). With it, the origin is matched per request, an unlisted one gets nothing, and
  every answer carries `Vary: Origin` (the constant needs none). Cloudflare's default cache
  key includes `Origin`, so an answer cached for the site isn't replayed to the app; a custom
  cache key or another CDN must keep it. `PATCH` joins the allowed methods only with the setting on, since binders, leagues
  and devices use it, and so does a 10-minute `Access-Control-Max-Age`: without one a browser
  forgets a preflight after about 5 seconds, and most of the app's calls would pay a second
  round trip on a phone's connection.
- **The play socket needs no entry.** CORS doesn't apply to WebSockets, and the room socket
  checks no `Origin`: its credential is the seat token in the first frame, never a cookie, so a
  foreign page that opens it is only a spectator with the room code.

## App sign-in

The packaged mobile app can't use the site's own login: Turnstile only answers on
`PUBLIC_SITE_URL`'s host, and the refresh cookie is `SameSite=Lax` on another origin. So it signs in
through the system browser, by the CLI's flow, and keeps the refresh token itself. All of it is off
until `APP_AUTH_REDIRECT_URIS` is set: a `redirect_uri` is then a 422, a token in a body is
ignored, and the CLI and the site behave as they always did.

- **Not an OAuth `tcgo_` token.** That is a delegated credential: price alerts, play rooms, device
  pairing, API keys and account deletion refuse it (`session_required`). The app is the first-party
  client and needs those (the stores require in-app deletion), and widening `tcgo_` to cover them
  would widen it for every third-party client.
- **The system browser, not an embedded webview** (RFC 8252 §8.12). The user sees the real address,
  has their password manager and existing session, and the app never sees the password. A webview
  gives none of that, and Turnstile wouldn't run in it.
- **The server checks the callback; before this, only the page did.** For the CLI that is enough:
  the page accepts loopback alone, and a program on the user's machine is outside what the server
  can judge. A callback into another app is worth a list, a binding to the code, and a second
  check at the exchange.
- **Custom scheme now, claimed https link later.** Any installed app may register a custom scheme,
  and which one opens is the OS's choice; a claimed link is tied to the app's signing identity
  through a file on the host. That file needs an Apple Team ID and an Android signing fingerprint
  we don't have yet. When we do, it is a new entry in the setting (and the file on that host),
  with no protocol change. The link must be on **another host** than the site: with the app
  missing, the browser just loads the URL, and on our own origin the code would reach the SPA's
  JavaScript.
  - **What PKCE stops:** an app that hijacks the scheme gets a code it can't redeem, because only
    the app that started the sign-in holds the verifier. A wrong verifier doesn't spend the code
    either, so the thief can't lock the real app out.
  - **What PKCE doesn't stop:** a malicious app that registers our scheme and starts **its own**
    sign-in, with its own verifier, and gets the user to approve it. Any local program can do the
    same with the CLI's loopback today. What stands in the way is the user's click on a page that
    says it grants full access and to continue only if they just tapped "Sign in" in the app. iOS's
    `ASWebAuthenticationSession` also returns the callback to the app that opened it, whoever else
    registered the scheme. Only a claimed link closes this.
  - **A remote attacker gains nothing:** a link sent to a victim can only deliver the code to the
    app on the victim's own device, which has no matching `state` or verifier.
- **A refresh token in a body.** `HttpOnly` protects a token from scripts in a page; an app's
  equivalent is the Keychain / Keystore, and it can only store what it can read. The cost is real:
  JavaScript in the webview handles the token for the length of a call, so an XSS there could take
  a long-lived credential, which on the site it can't. The shell must keep it in native secure
  storage — never `localStorage`, IndexedDB or a store that outlives the call.
  - **No new power for an XSS on the site.** One can already authorize a CLI code with its own
    verifier and have the exchange made elsewhere. It still can't read the cookie's token, which is
    why no route turns a cookie into a body: a script could call it with the visitor's cookie.
  - **No CSRF.** The body's token is not ambient: a page that can send it already has it. Body mode
    ignores the cookie and sets none, so it can't be used to act on, or replace, a visitor's
    session.
  - **A lost answer is a lost session.** If the rotation commits and the app never receives the
    new token, the old one answers `refresh token superseded` and the user signs in again. The
    site has the same gap, but a phone drops requests more often. The rule is kept anyway: an
    unused successor looks the same when a thief holds it.
- **Turning it off** stops the app's sessions from refreshing but revokes nothing; turning it on
  again revives them. To end sessions, revoke them (password reset, sign-out).
- **Self-hosted servers** are not in v1. The protocol names no host: a server opts in by listing
  the app's callback and origins, and the app would need a server picker, remembering which server
  a pending sign-in belongs to.

## Public API keys (issue #284)

- **Same routes, not a new surface.** API keys authenticate the *existing*
  collection/wish-list endpoints rather than a duplicated `/api/v1/...` tree. The
  whole design is: teach the one `AuthUser` extractor to also resolve a `tcgl_`-labelled
  bearer credential to a user, and every per-user endpoint accepts a key for free.
  The alternative (a parallel public router) would double the wire surface and drift.
- **`Bearer tcgl_…`, not `X-Api-Key`.** Reusing the `Authorization: Bearer` header
  means zero CORS changes (`AUTHORIZATION` is already allow-listed) and one credential
  path. A JWT is three base64url segments and can't start with `tcgl_`, so the two
  never collide — the extractor branches on the label.
- **SHA-256, not argon2.** A key is 32 CSPRNG bytes — already uniformly random — so a
  fast hash is correct (argon2 is for low-entropy passwords) and, crucially, lets the
  auth path resolve a presented key with a single indexed lookup on `token_hash`. The
  plaintext is returned once and only the hash is stored (mirrors refresh/email tokens).
- **Scope enforced by extractor, not by method.** `read` vs `read_write` can't be a
  pure HTTP-method check because `POST /owned` and `POST /counts` are *reads*. So
  reads take `AuthUser` (session or any key), writes take `WritableUser` (session or a
  `read_write` key; a read-only key → **403**), and this is explicit per handler. A
  bad/expired/revoked key is **401** (invalid credential); a valid read-only key on a
  write is **403** (valid but unauthorized) — the two are deliberately distinct.
- **Keys can't manage keys.** Management (`/api/auth/api-keys`) uses `SessionUser`
  (JWT only) so a leaked key can neither mint more nor revoke its siblings — a
  compromised key is contained to *using* the API, and the real session can revoke it.
- **Rate-limit parity.** The per-user limiter had to be taught to resolve a `tcgl_`
  token to its user id (one extra indexed lookup, only for key traffic — a JWT still
  takes the pure-crypto fast path), or keyed requests would silently bypass the
  per-user quota. Extracting the key token *before* the `await` keeps that middleware
  future `Send` (a `&Request` held across the await isn't, since axum's `Body: !Sync`).
- **Soft revoke + optional expiry + a per-user cap (25).** Revocation is a `revoked_at`
  stamp (audit trail; an in-flight request sees it), expiry is optional per key, and
  dead (expired/revoked) rows are pruned by the same 6h maintenance loop as the other
  token tables. `last_used_at` is a best-effort, ≤once/60s throttled write so a busy
  key doesn't pay a DB write per request. The cap is **exact**: creation runs in one
  transaction under the password reset's per-user lock (`auth::api_key::issue_for_session`
  — taken anyway, so a key minted while a reset commits can't outlive it), which also
  serialises one user's creates, so the count and the insert can't race. Key creation is
  rare, so the user-row lock costs nothing that matters (it used to be a count, insert,
  re-count-and-roll-back dance to avoid one). A password reset revokes every one of the
  user's keys (see §Password-reset invalidation).

## OAuth authorization server

Hosted MCP clients (claude.ai, ChatGPT, Claude Code) can't paste a `tcgl_` API key: they
speak OAuth 2.1 (the MCP authorization spec). The command-line client could paste one, but
a browser sign-in that yields a scoped, revocable, refreshable token is a better default
than either a pasted key or a full-session browser login. So `OAUTH_ENABLED` (or
`MCP_ENABLED`) turns on a minimal authorization server (`api/src/oauth/`) issuing tokens
for two protected resources: the MCP endpoint and the REST API.

- **Two flags, OAuth implied by MCP.** `OAUTH_ENABLED` turns on the authorization server
  alone (for the REST API resource); `MCP_ENABLED` turns on the MCP endpoint, which is
  unusable without the authorization server, so it implies it (`Config::oauth_enabled`).
  The alternative — requiring operators to set both — only creates a broken half-on state
  to document. The MCP-specific pieces (its discovery documents and its resource as a
  target) stay behind `MCP_ENABLED` alone, so an instance that only wants CLI sign-in
  advertises no MCP endpoint it doesn't run.

- **Dynamic registration (RFC 7591), not Client ID Metadata Documents — yet.** The newer
  MCP spec prefers a client id that *is* an HTTPS URL to a metadata document the server
  fetches. Supporting that means an outbound fetch of an attacker-chosen URL on an
  unauthenticated path — it needs an SSRF-hardened client (private-range / link-local /
  metadata-IP blocking after DNS resolution, redirect refusal, size and time caps, caching).
  That is deferred; until it lands the metadata does **not** advertise
  `client_id_metadata_document_supported`, and every current hosted client falls back to
  dynamic registration. The cost of open registration is a table anyone can write to: it
  is bounded by the per-IP quota, the small body limit, and the maintenance prune (a client
  with no grant left that has been neither registered nor used for 30 days is deleted).
  The horizon is long on purpose: some clients save their registration and reuse the
  `client_id` on a later attempt, and a pruned id cannot be recovered by the client — the
  RFC forbids redirecting an unknown client back, so the user lands on the consent page's
  "invalid connection link" error, which tells them to remove and re-add the connection.
  (claude.ai registers afresh on every new connection and never meets this.)
- **Opaque hashed tokens, not JWTs.** Access tokens are `tcgo_<64 hex>` looked up by
  SHA-256 hash, exactly like API keys. A JWT would save one indexed lookup per MCP call but
  could not be revoked before expiry without a deny-list — and revocation (the grants list,
  RFC 7009 revocation, code replay, refresh reuse, password reset) is the feature. One lookup per tool call is
  cheap; the grant's `last_used_at` stamp is throttled to once a minute.
- **Two audiences, not one token for everything.** A grant is consented to *for one
  resource* — "an assistant talking to the MCP endpoint" or "an app calling the REST API" —
  and the token is audience-bound to it (RFC 8707). A single all-purpose token would
  silently widen every MCP grant to "everything an API key can do" (and every CLI grant to
  the MCP tool surface), and give a leaked token two places to be replayed. So each grant
  stores its resource, every consumer names the audience it serves, and a token for the
  other one is a 401 — the consent screen and the connected-apps list show which resource
  each grant is for (`resource_kind`). An absent `resource` keeps meaning the MCP endpoint
  when MCP is on (hosted clients that omit RFC 8707's parameter keep working) and the REST
  API otherwise.
- **On REST, an OAuth token gets API-key semantics.** An API-audience token is exactly the
  delegation an API key already is — a credential a user handed to a program — so it reuses
  the API-key authorization model wholesale rather than inventing a third: its grant scope
  maps onto the key scopes (`read` → read-only, `read write` → read-write), scope is the
  extractor (`AuthUser` / `WritableUser`), and `SessionUser` refuses it, so a token can
  never mint keys, approve another OAuth client, manage grants or reach alert channels.
  It is a separate `AuthMethod::OAuth` variant rather than a reused `ApiKey`, so the error
  messages can name the right fix and a future rule can tell the two apart; both ride the
  same per-user rate-limit bucket as the session. The price is that a `read write` API grant
  is broad — it can replace the collection, delete decks, rename the account's handle and
  publish a private collection — so the consent page says so in a short list
  (`web/src/lib/oauthConsent.ts`) rather than the one-line wording an assistant's narrow
  tool surface gets; narrowing the grant (refusing OAuth on identity or publication routes)
  would be a separate design change to this "wholesale" rule.
- **Revocation by the client (RFC 7009).** A client ending its own grant on logout is
  table stakes for a CLI. The endpoint revokes the **grant** (not just the presented
  token), because a grant is the unit the user consented to and the one switch every other
  revocation path flips; it answers every well-formed request identically (an empty 200), so
  probing it reveals nothing. The token must be presented with its own grant's
  `client_id`; beyond that it needs no further client authentication (public clients have
  none), since anyone holding the token could already use it — ending it is no escalation.
- **Consent lives in the SPA, not a server-rendered page.** The authorization endpoint the
  metadata advertises is the SPA's `/oauth/authorize`: the user is (or signs in) there with
  the normal session, and the page calls two `SessionUser` JSON endpoints (preview,
  approve/deny). That reuses the whole sign-in surface (Turnstile, email verification,
  session refresh) and the design system instead of a second login form on the API, keeps
  the API JSON-only, and makes "an API key (or OAuth token) can't approve a grant" fall out
  of the extractor.
  The price: the API never 302s itself — it answers `redirect_to` for the page to follow —
  so the "never redirect on a bad client / redirect URI" rule is enforced by answering an
  HTTP error *without* any redirect target in those cases. A client error found after both
  are verified is answered as data (error, description, host) with the error redirect
  offered behind a click, never followed by the preview's page on its own: registration is
  open, so a registered URI is anyone's, and an automatic hop would make the site an open
  redirector (RFC 9700 §4.11.2). The cost is one extra click for a genuinely broken client.
- **Loose per-IP quotas (register 30/min, token + revoke 120/min).** Hosted clients egress from a
  few shared IP ranges and register / refresh on behalf of *every* user of that platform, so
  a quota sized for one human (like `/api/auth/register`'s 5/min) would lock out every
  claude.ai user at once. Every credential these endpoints accept is 256-bit, so the quota
  only bounds cost (rows written, hashes computed), not guessing.
- **Refresh narrowing is refused, not implemented.** A refresh may restate the grant's scope
  but not change it (`invalid_scope`): tokens carry no scope of their own (the grant does),
  and a client wanting less can re-authorize. Simplest correct behaviour.
- **The refresh race window is a timestamp, not a successor link.** `auth::refresh` decides
  "benign double-submit" by following the consumed token's live successor; OAuth tokens have
  no successor column, so a spent refresh token presented again within 5 s of its spend is
  treated as the race (refused, grant kept) and anything later as reuse (grant revoked). A
  real attacker replaying within 5 s of the legitimate rotation is not detected — accepted,
  as the legitimate client's next refresh is unaffected and the window is tiny.
- **Code replay revokes without the verifier.** A spent code presented again revokes its
  grant whether or not the verifier is right (OAuth 2.1 §4.1.3's SHOULD). Someone who can
  see a code mid-redirect could therefore disconnect that one client — a nuisance, never a
  takeover, and preferable to letting a code leak go unanswered.

## MCP server

`MCP_ENABLED` turns on `/api/mcp`, a remote Model Context Protocol endpoint, so a user can
tell an assistant "add these cards to my collection" — or "start a deck from this precon and
swap in these cards", "import my Archidekt collection", "what does my deck still need, and
give me a TCGplayer link", "tell me when this drops under $5" — and have it search, confirm
with them, and write, or keep a game's life totals by voice through the life counter, run a
pod or league night over it — or sit down at the online table and play a game against it. Its
one hundred and five tools (one hundred and eleven on a deployment with printers on) cover nearly everything the REST API does for the user's own library; what
it deliberately leaves out is listed at the end of this section.

- **In-process in the API binary, not a separate service.** Every tool is a thin wrapper
  over a core the REST handlers already use (the search card leg, the all-cards listing's
  query builder, `/prints`, the art- and oracle-tag lookups, the batch counts, the atomic `adjust`, the
  life counter's `*_for` cores, and the catalog, holdings, import/export, precon,
  sealed-product, deck, sharing and price-alert handlers' bodies split out as `pub(crate)`
  cores — a pure move, so REST and the tool cannot drift; only `adjust_deck_cards`,
  `adjust_product_holding`, `move_card_holding`, `precons_shipped_in`, `holdings_export_page`,
  `delivery_status_for` and `missing_in_set_page` / `missing_totals_by_set` are new cores with
  no REST route over them yet). A separate MCP service would either call the REST API over
  HTTP (a second hop, a second auth translation, and a service that drifts from the API) or
  duplicate the query logic. In-process, a tool gets the exact REST semantics for free, the
  endpoint shares the API's auth seams, rate limiters, DB pool and deploy, and self-hosters
  run nothing extra.
- **"What am I missing from this set?" is one MCP call, over a core with no REST route.** The
  question took an assistant ~37 calls (page the set, page the holdings, diff, price), so
  `get_holdings_analysis` answers it: kind `set_missing` pages one set's unheld printings with
  an exact count and value, and the `sets` kind's collection rows carry the same two figures.
  - *Enumerated, not subtracted.* `missing_cards` is the set's grid printings
    (`catalog_cards`) less those a held card covers (`COALESCE(folded_onto_id, id)`), counted
    one by one — the rows the value sums over and the listing's own total — rather than
    `card_count − owned_cards`. The stored count is the provider's (it includes printings the
    catalog doesn't list) and `owned_cards` counts a held base and its held ★ twice, so the
    subtraction can be off by a few and could not be summed; the description says the two may
    differ instead of clamping one to the other.
  - *Cheapest finish, never etched.* The value is what completing the set would cost — one
    copy of each, at the lower of `usd` / `usd_foil` (`cheapest_single_cents`, the Secret Lair
    drops' floor). Etched is a price, not a holding, so it is ignored; an unpriced printing is
    counted apart, never valued at zero.
  - *Sorted and paged in Rust.* One set is bounded, and sorting by the same cents the total
    sums keeps the order and the figure one number (the catalog's SQL `price` sort is a
    `COALESCE`, not the minimum).
  - *MCP-only on `sets`, for the page's sets only.* Two extra queries per 50-set page, never one
    per set and never through `analytics_cache`; adding the fields to the REST
    `CollectionSet` would change a ts-rs wire type and cost every landing load the extra
    queries for figures the SPA does not show yet.
  - *No REST route yet.* The SPA has no "missing cards" view; when it gets one, the route
    wraps the same core (the precedent of `holdings_export_page` / `precons_shipped_in`).
- **The official `rmcp` SDK, not hand-rolled JSON-RPC.** MCP has had several revisions in
  18 months (2024-11-05, 2025-03-26, 2025-06-18, 2025-11-25, 2026-07-28), and the current one
  is a different wire era — stateless, no `initialize`, per-request `_meta`, mandatory
  `server/discover`, `resultType`, mirrored `Mcp-Method`/`Mcp-Name` headers — while every
  hosted client still speaks the legacy handshake. Serving both correctly (version
  negotiation, header/`_meta` consistency checks, the right HTTP status per error class,
  `Accept` and `Content-Type` rules, DNS-rebinding checks) is a lot of spec to track by hand;
  the SDK tracks it, and an upgrade is a version bump. It is used with a minimal feature set
  (`server` + `transport-streamable-http-server`) — its `auth*` features are client-side and
  one of them would pull a second `jsonwebtoken`.
- **Stateless JSON, not sessions or SSE.** Every request stands alone, so any instance can
  answer it and nothing is held in memory per client; one `application/json` reply per
  request suits the Cloudflare-fronted origin (no long-lived streams to buffer or time out).
  No tool needs server-to-client messages, progress or subscriptions.
- **Our own auth middleware, not the SDK's.** Authentication has to answer a real `401` with
  the RFC 9728 `resource_metadata` challenge before any JSON-RPC is parsed (hosted clients
  start OAuth only on that), and it has to reuse the API's credential seams (the per-user
  limiter's stash, `OAuthAudience::Mcp`, API keys). A small axum middleware does exactly
  that and hands the principal to tools through the request parts the SDK forwards.
- **API keys are accepted too.** A hosted client uses OAuth, but Claude Code and scripts can
  take a header; letting a `tcgl_` key work means "connect with an API key" needs no OAuth at
  all. Session JWTs are refused: the endpoint is for delegated credentials, which keeps its
  surface small and its scope model one thing (key scope / grant scope).
- **Read-only → `isError`, not an HTTP step-up.** The MCP spec allows a `403
  insufficient_scope` challenge to make a client re-authorize with more scope, but client
  support is uneven, it would fail the whole JSON-RPC request rather than one tool call, and
  an API key cannot step up at all. A tool result with `isError: true` and a message naming
  the fix ("reconnect and allow changes", "use a read_write API key") reaches the user
  through the assistant on every client, and nothing is written.
- **Short instructions, the detail in the tool descriptions; lean schemas under a byte
  budget.** Every connection pays for `tools/list` and the server instructions before the user
  says a word — they were 250,300 bytes of tool JSON plus ~17 KB of instructions, now 160,279
  bytes (~64 KB of descriptions, ~79 KB of input schemas; 157,908 at the diet, before
  `play_action`'s moves were closed with `additionalProperties: false`) plus ~2,700 characters — and the two
  are not read alike:
  - *The instructions are capped at 3,000 characters* (`INSTRUCTIONS_MAX_CHARS`, test-pinned).
    Clients cut them: Claude Code stops at 4,096 characters, mid-sentence, with
    "… [truncated]", so ~13 KB of the old text — its own copy of the confirmation rule, both
    carve-outs and the deck-seal explanation among it — never reached that client, while a
    2,000-character tool description arrives whole. Other clients may cut sooner, hence the
    margin. So the instructions hold only what must be seen before any tool is chosen, most
    important first: the safety rules, a few conventions, where to start. Everything else —
    what to show for each kind of change, the snapshot workflow, search idioms, analysis
    caveats, rate limits, the play-table loop and the deck seal — lives once, in the one
    tool's description where the assistant needs it (most of it already did: the instructions
    largely repeated the descriptions). The cost: an assistant learns a tool's rules when it
    reads that tool, not up front — acceptable because it must read a tool to call it.
  - *The confirmation rule is generic, not a list of names.* The instructions used to name
    the thirty-nine confirm-first tools and the fourteen previewable ones; every new tool grew
    both lists and the text past the cut. Now they say "before any tool that changes
    something, show exactly what will change — the tool's description says what to show — and
    get explicit confirmation; preview first where a tool takes `preview: true`", and the
    per-tool pins moved to where they bind: each write tool's description ends with its kind's
    sentence (tested against `is_write_tool`), each previewable tool's sentence asks for the
    preview first (tested against the schemas), and the instructions' exceptions sentence
    names exactly the six carved-out tools (tested). A rule stated once generally and once per
    tool, at the point of use, is harder to miss than a list the client may truncate.
  - *Schemas are stripped of generator noise in one seam* (`tools::input_schema` →
    `strip_schema_noise`): the root `$schema` (the 2025-11-25 spec says a schema without one is
    JSON Schema 2020-12 — the dialect rmcp generates, so the keyword says nothing; a client
    negotiating an older revision reads the same keywords, which these schemas use in their
    2020-12 meaning only, `$defs` reached through ordinary JSON-pointer `$ref`s), the Rust type
    name as `title`, `"default": null` on every optional field (absent already means none) and
    integer `format`s such as `uint32` (storage detail; `minimum`/`maximum` carry the bounds).
    About 16 KB, with no property, requiredness, type or bound changed — so the argument guard,
    the deck seal's walk and the preview detection, which read the schemas, are untouched.
    Number `format`s (`float`/`double`) and `$defs` descriptions are left for now.
  - *A tool definition is prompt text, so each fact is said once and the schema isn't
    restated.* The `///` doc comments on an MCP input type — its fields, the type itself and
    its enum variants — are what schemars turns into parameter descriptions, served to the
    model on every connection; a note for maintainers there (a REST twin, a history, which
    core it calls) is paid for by every user and helps no assistant, so those go in `//`
    comments. A fact lives in one place: workflow, caveats and when-to-use in the tool
    description, a parameter-specific fact on the parameter, an enum described once (a
    parameter's own doc or its variants', not both); what the schema already carries — type,
    enum values, bounds, `minimum: 1` on a page, required-ness — gets no prose, and a default
    the schema lacks stays in words. The result is self-describing JSON, so a description
    names only what the assistant needs to choose the tool or to read a non-obvious field
    honestly (null ≠ none, a floor, a count that isn't of physical cards), never every field.
    A parameter several tools share (`game`, `preview`, `handle`, `deck_id`, a printing's
    `card_id`) keeps one core wording, adding only that tool's qualifier — `preview`'s
    phrases are pinned by test. The wording pass that set this cut the tool list by
    about a third on top of the schema stripping; the cost is that an assistant reading one
    parameter in isolation may need the tool description beside it, which every client sends
    together.
  - *A byte budget, ratcheted.* `the_tool_list_stays_under_its_byte_budget` holds the
    serialized tool list under `TOOL_LIST_BUDGET_BYTES`, so growth is a decision: a new tool or
    a longer description that trips it trims first (`print_tool_sizes` shows where the bytes
    are) and raises the number deliberately; a wording pass lowers it.
- **Image URLs, not inline image blocks.** Inline images cost the assistant (and the user)
  tokens on every search and most clients don't render them for the human anyway; an
  absolute `image_url` (the existing CDN-cached image proxy) and a card-page `url` let the
  assistant show a link the user can open to check the printing. Showing cards inline to the
  human would need the MCP Apps UI extension — future work.
- **Batch tools.** A user dictates a pile ("a Sol Ring, two Arcane Signets, the foil
  Commander's Sphere…"); one `search_cards` call with every name and one `add_cards` call
  with every item is two round-trips instead of dozens, which is what makes the flow usable
  (and cheap) for an assistant. The caps (20 queries, 50 items, 100 copies per item; 100
  items for the deck card tools) bound each call's work.
- **Deltas, not absolute counts.** The holdings write tools go through the `adjust` core
  (the deck card tools through `adjust_deck_cards`, below): an
  assistant that means "add two" cannot accidentally overwrite a count it never read, two
  concurrent calls cannot lose an update, and removal saturates at zero so "remove one" is a
  safe undo. The tool returns the resulting counts for the assistant to report.
  `change_life` deliberately also accepts an absolute `set_to` — "I'm at 34" is how players
  state a total — and each change, relative or absolute, is still one undoable event.
- **"Newest printing" is the importers' rule, edge cases included.** A bare name resolves
  through `resolve_newest_printing_by_name`, the seam the collection and deck importers
  share, which excludes only foil-★ objects. So during a preview season the newest printing
  can be a spoiled card with a future release date, and an oversized display printing can
  tie with its precon twin (broken by ingest order). Filtering those here alone would make
  the assistant and the importers disagree about what a bare name means; the tool
  description already tells the assistant to show the set and confirm, and the user can name
  a set code to pin it. A query word that is exactly a set code does pin that set, even when
  it is also part of the name (`eld` / "Shi**eld**breaker"); a set-*name* word several sets
  share keeps the card leg's pick among them.
- **One search tool: `search_cards` with an optional `filter`, plus the two tag lookups
  (`search_art_tags`, `search_oracle_tags`).** A
  user also describes cards by what they look like or do ("the Avatar card with a fish in
  the art", "a blue squirrel"), not only by name. Rather than a tool per criterion (an
  art-tag tool, a set input, …), `search_cards` takes `filter`: the all-cards listing's own
  search grammar, compiled by its compiler and run through its builder, with `art:` and
  `otag:` as just two leaves beside `set:`, `t:`, `c:`, `year`, `a:`, `o:`. One compiler and no second
  vocabulary: the grammar is documented, tested on both backends and familiar to assistants
  from Scryfall, and a filter or sort added to the listing is automatically in the tool.
  - **The no-filter mode is kept intact** — the card leg, the newest-printing swap and the
    set-code pin — because "add these named cards" is the flow the tool exists for, and its
    printing rules match the importers'.
  - **Filter mode skips the newest-printing swap.** The printing a filter matched (the
    tagged artwork, the `set:` asked for) is the answer; swapping in the newest printing of
    the name would replace it with one that may not match. For the same reason a query word
    is only a name word there — sets and numbers are `set:` / `cn:`.
  - **Defaults `unique:cards` + EDHREC order, directives honoured.** One printing per card
    (a printing that matched, since the fold runs over the filtered rows), most popular first,
    is what "which card is this?" wants; `unique:prints` (every matching printing — "every
    Sol Ring with that art"), `unique:art` and `order:` / `direction:` override exactly as on
    the listing, because this is the general search. `has_more` is one row of over-fetch, no
    `COUNT(*)`. The cost: `filter: "set:dsk"` answers distinct card **names** — a set's
    showcase / borderless / extended variants and duplicate printings fold away, the walk
    never matches `get_set`'s `card_count`, and `set:x (cn:1 or cn:300)` drops one of two
    numbers that are the same card. Rather than a set-specific default (a second vocabulary),
    every place that teaches the set walk or a set + number lookup says `set:<code>
    unique:prints` (`order:number` for collector order).
  - **Only a filtered listing pages.** `page` (with `limit` up to 100, default 25 — a
    listing that omitted `limit` used to walk a set 5 cards a call) walks a filter with at
    most one query by offset — "every card in `set:blb`" is a loop until `has_more` is false,
    with no total (a `COUNT(*)` per page would double every read). A batch of several queries
    is a lookup, capped at 10 each and refused past page 1, and so is the no-filter mode,
    whose order is a relevance rank plus a printing swap — a page 2 of it would answer
    nothing an assistant asks. A lookup keeps its default of 5: it is a batch of names whose
    first hit is usually the answer.
  - **The grammar inputs take 1000 characters, not 200.** One `set:x unique:prints (cn:1 or
    … )` call fits ~90 collector numbers instead of ~15; the compiler's own 4096-byte,
    256-token and depth-64 bounds (REST `q`'s only limits) still guard the SQL, and 1000
    four-byte characters stay under 4096 bytes. One const (`tools::MAX_SEARCH_SYNTAX_CHARS`)
    covers every tool input in that grammar; plain name/substring inputs, which compile to
    `LIKE` terms per word, stay at 200.
  - **`compact` is opt-in, and a boolean rather than a `fields` list.** A full row's
    `image_url`, `url` and `set_name` are derivable from `id` and `set_code`, and on a long
    listing they are roughly two thirds of the payload. But the server's rule is that the
    user sees the image link before any collection change, so the default keeps the links on
    every row (and the wire shape byte-for-byte); `compact: true` moves them into one `links`
    object of URL templates (built by the real links' own functions, so they cannot drift),
    and the descriptions say to build the image link from it before a change. A `fields`
    list would be a projection vocabulary to validate, document and keep in step with every
    row shape for a saving the one boolean already captures — and an assistant could drop
    `id` with it.
  - **An unknown art tag, oracle tag or set code is an empty result, not an error**
    (Scryfall's behaviour, and the compiler's). That is the accepted cost of reusing the
    grammar; it is mitigated by a static `note` on every empty filter result pointing at
    `search_art_tags` and `search_oracle_tags`.
  - **`search_art_tags` is kept** because Tagger slugs can't be guessed (`sword` or
    `swords`? `squirrel-warrior`?): it maps each depicted thing to candidate slugs with their
    artwork counts, through the tag browser's own `?q=` lookup. Slugs are singular and the
    match is a substring, so its description steers the assistant to singular base words
    and to read an empty list as "try a shorter form", not "no such art".
  - **`search_oracle_tags` is its twin for roles** (issue #760) — "ramp in Golgari under $2
    that I own" is the commonest deckbuilding ask, and `ramp` / `mana-rock` / `spot-removal`
    are just as unguessable. One engine (`tools::tag_lookup`, a `TagVocabulary` per kind)
    serves both, with the same caps and shape; only the wording differs (`count` is cards,
    not artworks). The slug then goes to `search_cards`' `filter` **or** `list_holdings`'
    `query` — a tag is a card property, so it is a legitimate leaf of the shared grammar
    there too — and `get_card`'s `include` gains `oracle_tags` beside `art_tags`.
- **`search_keywords` and `list_releases`: catalog facts, not new vocabularies.** Both are
  read-only and the same for every caller. `search_keywords` is the glossary's own name
  search (the universal search's keyword leg), so "flying" answers Flying first through the
  existing prefix rank rather than a special exact-name path, and it matches names only — an
  assistant asking "what does X do" has the name. It omits the entry's `slug` and
  `match_mode` (the link carries the slug; `match_mode` is the SPA's text-matcher hint), and
  the default `limit` is 3 because the exact keyword leads. Cards *with* a keyword stay in
  `search_cards`' `filter` (`kw:`), not a second card search.
  - **`list_releases` projects the calendar response instead of returning it.** The REST
    payload nests every set's precons and sealed products whole (prices, images, colour
    identities) because a calendar page renders them; that is thousands of tokens for a big
    set. The tool keeps identity, date, size and links, plus the first 10 precon / 8 product
    names beside exact counts, and caps each list at 100 entries with `*_omitted` counts (a
    year can hold well over a hundred drops; the cut ones are the latest). Beside each count
    rides `*_next_from`, the **first left-out entry's** date, and the assistant continues with
    `from` set to it — not the day after the last listed entry, because a cut can land inside
    one day (a superdrop puts many drops on one Monday) and a later `from` would skip that
    day's left-out entries. The price is that entries already listed on that date come back
    in the next answer; the description says so. The window rules stay the core's — the tool
    never re-decides a default or a cap.
  - **A drop's first date rides a `serde(skip)` field.** The REST payload signals a straggler
    listing (a drop that began before the window) by `sale: null` with `sale_time_unknown:
    false` (issue #750 split the two: `sale: null` alone used to mean "not a Monday" as well).
    The tool reports the real first date in words, so `release_calendar` carries
    `first_released_at` on the drop DTO with `#[serde(skip)]`: the JSON, the OpenAPI schema
    and the ts-rs type are unchanged (verified identical), and no second query or core is
    needed.
- **`search_rules`: the rule text to cite, bounded per call** (issue #761). Rules questions
  (layers, priority, state-based actions) are what an assistant most confidently gets wrong,
  so the tool returns the Comprehensive Rules' own text with rule numbers and the effective
  date to cite — it never adjudicates, and says the CR is not tournament policy. It rides the
  rulebook's lookup and search cores unchanged; only the shape is projected (ancestors cut to
  a heading or a sentence's opening; children carry no per-row link — the rule asked for and
every hit do, a glossary term's being the rules page searching for it, since a term has no
page of its own). Two choices to keep:
  - **A number-shaped query never falls back to words.** `999.9` searched as words would
    answer rules that merely mention the digits, and an assistant reads the first hit as the
    rule it asked for. A miss is that query's `error` naming the effective date, so the
    assistant checks the number or rephrases — a typo cannot become a confident wrong
    citation.
  - **One byte budget per call, not only per-query caps.** A single lookup can be ≈ 23 KB
    (rule `707`) and a call carries ten queries, so per-query caps alone allow ≈ 230 KB —
    past what MCP clients take in one result (and the server sends it twice: structured and
    as text). The results share 48 KiB in query order; past it a result keeps its rule and
    its leading children or hits and **names** the rest (`omitted`), or is its query alone,
    so nothing is dropped silently and the assistant can re-ask. The bound is real for every
    valid input: a cut result pays for its own `omitted` and `truncated`, and each result is
    fitted with the stubs of the queries after it set aside (a stub echoes its query whole —
    ≈ 1.2 KB for 200 JSON-escaped control characters), so `results` never passes 48 KiB.
    Cuts fall between whole
    entries, never inside a rule's text — a half-quoted rule is worse than a missing one.
    Ten queries (not the name tools' twenty) because answers are text-heavy and share the
    budget; the default five hits because the heading or glossary term ranks first.
- **Deck card edits are deltas too, through a new core with no REST twin yet.** The deck
  page's REST write is an absolute `PUT …/cards/{id}` (the add-cards box knows the row's
  current counts because it renders them); an assistant usually has not read the row, so an
  absolute set would let "add two" overwrite a count it never saw and let two calls lose an
  update — the reason the holdings tools are deltas. `decks::adjust_deck_cards` applies a
  whole batch in one transaction, `touch_deck` first (the same per-deck serialisation the PUT
  and the move use), so a 100-item edit's **card writes** are all-or-nothing on a cap breach
  and two items on one row compose. No REST route exposes it yet because the SPA has no caller
  that wants deltas; adding one later is a thin handler over the same core.
- **A deck tool call is not one transaction, on purpose.** What rides the card transaction
  is the card deltas; the steps before it reuse REST cores that each commit on their own — a
  missing section through `create_section_in`, a new deck through `create_deck_for` /
  `copy_precon_into_decks` (whose `insert_deck_with_cards` seam owns its own transaction).
  Threading one transaction through all of them would fork those cores for the tool, which
  is exactly the drift the shared-core rule exists to prevent. (Issue #774 widened the deck
  cores to any connection — their `_on` forms — so a **preview** runs a call's steps on one
  transaction it rolls back, below; a real call still commits step by step, and `create_deck`'s
  cores still own their transactions.) So every check that needs no
  DB runs first, and a later failure leaves the created sections (or the new deck) in place
  and reports the error — an empty section or a deck without its extra `cards` is visible
  and harmless — and `create_deck`'s error names the deck and its `deck_id` and says to use
  `add_deck_cards`, because the assistant's natural retry (`create_deck` again) would make a
  duplicate. A move is the REST move core per item, so each item is its own transaction
  and one item's "card not in that section" is that item's error. Before any write, a move
  call dry-runs its items in order over in-memory copies of the deck's sections and
  holders, so a printing moved twice in one call is found where the first item put it and a
  target section is created only for an item that can move; that costs one holder read for
  every resolved card rather than a transaction around the call, and leaves only a
  concurrent edit (or a failure inside the core) able to strand a new empty section.
- **Sections by name, created on demand.** Section ids mean nothing to a user, and a user
  says "put it in the sideboard" or "a Ramp section"; names are unique per deck, so the name
  is the address (exact, then case-insensitive — but REST's uniqueness is exact, so when a
  name matches several sections only ignoring case the tools refuse it as ambiguous rather
  than pick the first, which for `delete_deck_section` would delete the wrong one; and the
  MCP section tools refuse to create or rename into such a pair). Adding to or moving into a section the deck
  lacks creates it — through the REST create's core, maybeboard flag seeded by the same name
  rule import uses — instead of failing and making the assistant learn a second "create
  section" tool for the common case (`create_deck_section` exists for an empty section or an
  explicit maybeboard flag); the created names are reported so the user sees them.
  Removing never creates (there is nothing to remove from), and a printing held in several
  sections is a per-item question back to the user rather than a guess. The command zone is
  simply the section named `Commander`, because that is what the legality and colour readers
  key on (in a format with a command zone) — the descriptions say so rather than inventing a
  "commander" input. For the same reason a precon's tile field is `face_card`, not
  `commander`: the browse tile's face card is the first card upstream lists when the deck has
  no command zone (a Jumpstart theme), and only `get_precon`'s `board: "commander"` rows say
  what the command zone holds.
- **Deck descriptions are whole except in the listings; the list pages in memory.**
  `update_deck` replaces a description whole, so every tool an assistant would edit from
  (`get_deck`, and the create/update echoes) returns the stored text whole (≤ 4000
  characters) — a cut read followed by a whole write would silently drop the rest. Only the
  listings — `list_decks` (up to 100 a page), `get_public_profile` (up to 25,
  `MAX_PROFILE_DECKS`) and `find_decks_with_card` (up to 100) — cut it to 200 characters, through one `DeckSummary::listed`. `list_decks`
  pages (`limit` ≤ 100, `page`, exact `total`) and narrows to a folder **in memory** over
  `user_decks`' whole answer rather than a new paged query: a user holds at most 1000 decks a
  game, the core already builds every header, and one more SQL shape would be one more
  place for the REST list and the tool to drift. A `query` (the precon/product every-word
  name rule, applied in `user_decks`' query before any header is built) still narrows first. `update_deck` is annotated destructive
  because it can overwrite or clear those fields.
- **`get_deck` folds legality in; the analysis reads are one tool with a `kind`.** The
  question an assistant gets after an edit is "is it legal now?", so `get_deck` carries the
  `/legality` verdict (`null` without a tracked format) through the same `analyse_legality`
  core. The reads (stats, legality, mana, roles, bracket, tokens, combos, pricing,
  suggestions, goldfish) are `get_deck_analysis { source, kind }` rather than ten tools:
  ten more entries would crowd every assistant's tool list for questions users ask now and
  then, the reads share one input (a deck) and one rate class, and the few kind-specific
  inputs (`card` / `cards_seen`; `seed` / `mulligans` / `bottom` / `draws` / `opening`;
  `sections` for both stats and goldfish; pricing's `page`) are refused on the wrong kind
  rather than silently ignored. One tool also means one place that charges the Analytics class.
  Each kind forwards **every** input its REST read takes — a goldfish that could mulligan
  but not choose what goes to the bottom, or deal but not draw, is half a London mulligan —
  but `sections` takes **names**, not the REST ids (resolved like every deck tool's, a deck's
  only once it is proven readable so a refusal never lists another user's sections), and
  `draws` stops at 100 where REST allows 500: the answer lists every card in the hand, and
  100 already draws a whole Commander library.
  `legality` became a kind too once the tool could analyse a precon — a source `get_deck` does
  not read — and it is the same projection as `get_deck`'s (which, with a `handle`, carries a
  public deck's verdict through that same projection), so the two cannot disagree.
- **Precons and public decks are sources of `get_deck_analysis`, not tools of their own.**
  "Is this precon any good in a bracket-3 pod?" should not require copying it into the user's
  decks first, and a public deck someone links is the same question. A `source` (exactly one of
  `deck_id`, `deck_id` + `handle`, `precon`) keeps one tool and one projection; each source
  serves exactly the kinds its REST surface does — `suggestions` reads the caller's own
  collection and is memoised per deck, and a precon has no pricing route (its value is
  `get_precon`'s `price_usd`) — refused with the reason rather than approximated.
- **Precon and public-deck analysis charge the Analytics budget, unlike their REST
  mirrors.** On REST those routes are anonymous, CDN-cached reads under a per-IP public class.
  An MCP call passes through neither the CDN nor that per-IP class (only `IpRoute::Mcp`'s
  generous 600/min), so without the charge a token could drive an uncached whole-deck fold —
  token, combo and price lookups included — at the General 300/min. The work is the owner's
  analysis's, which *is* Analytics; one rule for every source also keeps the description, the
  refusal and the tests uniform.
- **Compact projections with caps, not the REST DTOs.** Each analysis DTO is built for a
  panel: chart colours and labels, the bracket ladder, section ids, full `Card` payloads per
  row. Returned whole, a 100-card deck's roles or pricing is a large payload the assistant
  pays for on every call and mostly never reads. The tool projects each kind to a compact shape (`CardLine`s, the presentation fields
  dropped) and caps every per-card list (20–50 entries, combo text at 400 characters) — but
  the cut is never silent: every capped list keeps its **exact count** beside it with a
  `truncated` flag, and no caveat is dropped (a `null` stays unknown, the bracket stays a
  floor with its note, combos keep `available`, mana keeps its caveats, the goldfish echoes
  its seed), because the caveats are what stop an assistant from over-reading the numbers.
  Pricing's rows **page** rather than cap: "swap everything to its cheapest printing" needs
  every row's target, so a 50-row cut would make the SPA's swap-all impossible on a bigger
  deck. A page is a window over the core's one stable order (price, name, row identity),
  and the totals and `swappable_count` stay the whole deck's on every page — the invariant
  that `total_usd` is the deck's value cannot depend on which page was asked for.
  Suggestions is the exception in mechanism, not in rule: its core answers the
  `analytics_cache`'s serialised body (the REST read's exact bytes), so the tool parses that
  body through a narrow private mirror of the wire shape rather than recomputing it or
  changing what the cache stores — the cost is one more place to keep in step when
  `DeckSuggestions`' kept fields change.
- **A compact `CardLine` without links.** A decklist is up to 500 rows and a sealed page 100;
  `CardSummary`'s two absolute URLs (image + page) per row roughly double the tokens for links
  the assistant rarely shows. `CardLine` keeps what a decklist reads (name, set, number, type,
  cost, prices) and the descriptions point at `search_cards` / `list_printings` for a card's
  links when the user wants to check a printing. (`list_holdings` keeps a page `url` per
  row, which its `compact: true` trades for the `links` templates.)
- **`get_card` mirrors only four stores.** An assistant has no SPA to build "Where to buy",
  so `get_card` rebuilds the card page's links (`card_detail/stores.rs`, a mirror of
  `buyLinks.ts`) — but only TCGplayer and Cardmarket (the two that deep-link the exact
  printing by id) and the other featured stores (Card Kingdom, MTG Mate), not the twenty-odd
  regional ones: each mirrored template is one more place to keep in step, and the raw
  `store_ids` beside them let a client build any other.
- **Deck writes ride the General bucket.** MCP deck writes — cards, sections, folders,
  printings — are ordinary deck edits, not imports, so they share the per-user General bucket
  like every other MCP call rather than a class of their own; the caps (100 items, 100
  copies) bound each call's work.
- **The stricter classes are charged in the tool, not by classifying `/api/mcp`.** On REST
  the per-user class is picked from the path (`UserRoute::from_path`): the analysis reads
  are Analytics (30/min) and an add-to-collection is Import (10/min), because each does far
  more work than a page read. `/api/mcp` is one path for one hundred and five (with printers, one hundred and eleven) tools, so classifying it
  would put every search under the analysis or import quota, and peeking into the JSON-RPC
  body from the limiter would couple the middleware to the protocol. Instead the tools
  that do that work (`get_deck_analysis`, `get_holdings_analysis`' analytics kinds,
  `get_buy_list`, `get_shared_cards`, `get_buildable_precons`, `get_needed_cards` with a
  `precon`, and `export_holdings` → Analytics; `add_deck_to_collection`,
  `import_collection`, `import_deck`, `create_deck` with `from_opening` and the binder gap
  writes `fill_binder_gaps` / `add_binder_gaps_to_wish_list` → Import) charge the class themselves through `ratelimit::charge_user_class`,
  which runs the middleware's own private `charge` — same switch, same
  `rl:user:<class>:<uid>` buckets, same Redis fail-open — so the assistant and the app drain
  **one** budget and an MCP connection cannot multiply a user's analysis or import rate.
  `StricterClass` has no General variant (the middleware already charged General for the
  request, and a second charge would count every MCP call twice). The charge comes after the
  argument checks — they read nothing, and a malformed call is the caller's to fix whatever
  its budget (REST, which charges by path, spends a unit even on those) — and before any DB
  read, so a refused call is an `isError` naming the wait with nothing computed or written.
  A tool result rather than a `429` for the read-only refusal's reason: it reaches the user
  through the assistant on every client, and the other tools stay usable.
- **`add_deck_to_collection` is exposed, behind its own warning.** On REST it is the
  importer's merge (`collection_import::merge_holdings`), additive and not idempotent, in the
  Import rate class. That made it risky to hand to a chat (a retry doubles the cards), but "I
  bought this precon, add it" is one of the most natural requests, and the alternative — the
  assistant reading a 100-card list and calling `add_cards` in batches of 50 — is slower,
  bypasses the one merge the REST routes use, and doubles just as easily on a retry. So
  the tool is the REST core with the guard rails restated: exactly one of `deck_id` /
  `precon`, the Import class charged in the tool, and a description and confirmation sentence
  that say a second call adds everything again.
- **Sealed-product holdings are deltas through the card adjust's engine.** The same reason
  the card tools are deltas (an assistant has not read the count it would overwrite; two
  calls must not lose an update) applies to sealed products, so `add_products` /
  `remove_products` go through a new delta core, `adjust_product_holding`. It is not a second
  write path: the two product holding tables implement the card engine's `CardHoldingTable`,
  so the write-first `ON CONFLICT DO UPDATE` with its saturating `CASE`, the rollback over the
  per-row maximum and the both-zero delete are the card adjust's one tested statement on both
  backends, and `HoldingDelta::validate` gives both the same `422`s. A per-table copy would
  have been a second place for the Postgres lost-update bug the engine exists to prevent. The
  core is dispatched by `HoldingsSurface` (one function, not one per twin) and has no REST
  route yet, like `adjust_deck_cards`.
- **A wish-list product write bumps nothing.** The product write's side effects live in one
  seam, `after_product_write`, which the absolute `PUT` and the delta core share. Its
  Collection arm bumps `analytics_cache`, because collection value history, value change and
  movers include sealed products; its wish-list arm is empty — as the wish-list product `PUT`
  always was — because the wish list's only cached analytics read, the breakdown, covers
  cards only. Bumping anyway would orphan the cached wish-list breakdown for nothing; a
  wish-list analytics read that starts reading products is the point to add the bump there.
- **Section deletion re-files into the REST core's fallback, unchanged.** `delete_deck_section`
  moves the cards to the deck's first remaining section in display order, whatever it is —
  even `Commander` or a maybeboard — because that is `delete_section_in`'s rule and the deck
  page's; a smarter MCP-only target (say, `Mainboard` when present) would make the same
  deletion land cards in different places depending on the client. Instead the tool reports
  where they went (`moved_to`, computed by restating the core's rule before the delete), and
  its description tells the assistant to move the cards with `move_deck_cards` first when
  they should go elsewhere. The last section stays (the core's `409`); update, delete and
  reorder never create a section, and a reorder must name every section once, so a partial
  list is refused rather than guessed at.
- **Existing MCP grants gain the new powers without re-consent.** Scopes stay `read` /
  `write`, and a grant names a scope, not a tool list, so an assistant connected before the
  deck tools shipped — or before the folder, section, printing, analysis, add-to-collection
  and sealed-product holding tools — can read and (with `write`) use them without the user
  seeing the new consent wording; that text (`lib/oauthConsent.ts`) changes for new grants
  only. Accepted deliberately: the powers are the same kind the grant already had (the
  user's own library, every change behind the assistant's explicit-confirmation
  instructions — the life-change carve-out below aside), per-tool scopes would fragment the consent page and the read/write model
  every client understands, and a user can revoke a grant from the API & apps page at any time.
  This bullet once said that a tool reaching beyond the user's own library (publishing,
  account settings) would be the point to add a scope and force re-consent. `set_sharing`
  shipped under the existing `write` scope instead: an API-audience `write` grant already
  covered the REST visibility toggles, a third scope would split the one read/write model
  every client and the consent page use, and the publish is held behind the strongest guard
  rails the server has (annotated destructive, its confirmation naming the public URL and
  "visible to anyone on the internet", a username required first). New grants see publishing
  in the consent wording; older grants pick it up without re-consent like every other tool —
  an accepted cost a future owner may revisit by adding a scope. Account settings stay out
  (below).
- **`set_sharing` is annotated destructive.** It deletes nothing, but it overwrites a stored
  flag (the convention `update_deck` and `rename_deck_folder` follow), and a publish cannot be
  fully undone: whatever someone saw or copied while a list or deck was public stays out after
  it is made private again. Hosts that put destructive tools behind an extra prompt should do so
  for a publish; for an unpublish the cost is only an extra click.
- **A `handle` argument on the existing reads, not a parallel `list_public_*` family.** A
  public profile's lists and decks are the same shapes as the user's own, so `get_holdings`,
  `list_holdings`, `get_holdings_analysis`, `list_product_holdings`, `list_decks`, `get_deck`,
  `get_deck_analysis`, `copy_deck` and `add_deck_to_collection` take an optional `handle`
  instead of a second family of near-identical tools — the tool list stays short, the
  assistant learns one shape, and only `get_public_profile` (the one shape with no private
  twin) is new. The reads go through the public routes' own resolvers, so "private" and
  "unknown" stay indistinguishable exactly as on REST, and one validation helper with one cap
  serves every tool. `get_holdings` with a `handle` reads one list per call rather than both,
  because each list is its own public surface with its own flag: answering both at once would
  need a combined "one of them is private" shape that the REST overlays never give.
- **New holdings reads are kinds and inputs on the existing tools, not new tools.** The by-drop
  / by-treatment groupings and the sealed per-set tiles are `get_holdings_analysis` kinds
  (`set_drops`, `set_subtypes`, `product_sets`) and the dropped `ListParams` fields are inputs
  on `export_holdings` / `get_buy_list` in `list_holdings`' own vocabulary
  (`HeldListOptions`). The bulk cutoff is an input (`bulk_max_cents`), not a server-side read of
  the user's setting, because that setting lives only in the browser (`stores/bulkThreshold.ts`)
  — the assistant passes it when the user names it, and the answer says which cutoff applied
  (`bulk_cutoff_cents`). Out of range is refused, where REST clamps: a tool argument is a
  model's guess, and a silent clamp would report a figure for a cutoff nobody asked for.
- **Public reads over MCP ride General, not REST's per-IP public class.** That class exists to
  bound anonymous, CDN-cached traffic per address. An MCP call is authenticated, never
  CDN-cached, and already behind `IpRoute::Mcp` and the per-user General bucket, so a second
  per-IP charge would only throttle the users of a hosted assistant together (they share
  egress). Where a public read does heavy work, the work's own class is charged (analysis →
  Analytics, add-to-collection → Import).
- **Price-alert rules over MCP; channels never.** Alerts were session-only because the
  `alert_channels` row holds delivery credentials (a Discord webhook URL, a Telegram bot
  token): a leaked credential must not read or redirect a user's notifications. That reason is
  about the *channels*, not the *rules* — a rule is a card id, a finish, a direction and a
  threshold, no more sensitive than a collection row, and "tell me when this drops under $5"
  is exactly what users ask an assistant. So the MCP server exposes the rules, through the REST
  cores so nothing forks, while the channels stay session-only: the worst a leaked MCP
  credential can do is create, change or delete alerts, never learn where they are delivered or
  send them elsewhere. The tools still need to say when an alert cannot reach the user, so they
  read the channels as booleans only (`delivery_status_for`, which never returns the row) plus
  the app's alerts URL; setting a channel up stays a signed-in task in the app. The REST routes
  were deliberately *not* opened to API keys or API-audience tokens: that would need a new scope
  or splitting the channel routes' extractor, and the MCP surface was the one asked for.
- **Replace-mode collection import is exposed, destructive and confirm-first.** "Make my
  TCGLense collection match my ManaBox export" is a real request, and replace is the only mode
  that answers it; leaving it out would push users to delete cards one call at a time. It is
  the REST import (same wipe guard — an import matching no card changes nothing), annotated
  destructive, and its confirmation sentence makes the assistant say that every card not in the
  import will be removed. A REST input the route would silently ignore (a `provider` beside
  pasted content, a `name` beside a deck link) is refused instead, so what the user confirmed is
  what runs.
- **Link imports are asynchronous, polled with `get_import_job`.** A collection link import is
  REST's background job (provider fetches, one import at a time across the server); holding the
  tool call open for it would outlast hosted clients' timeouts, so `import_collection` answers
  `queued` with a `job_id` and the assistant polls. The job stays in process memory as on REST
  (gone 15 minutes after it finishes or on a restart) — no new persistence for a status the
  user reads once. Pasted content is imported inline, as REST's text/CSV upload is.
- **`preview: true` runs the real core and rolls it back, rather than a second copy of the
  arithmetic** (issue #774). What a write will do is not always obvious from its arguments — a
  remove saturates, a section delete re-files cards into a fallback, a replace import deletes
  what it lacks, a restore drops cards that no longer resolve — so the confirmation an assistant
  shows should be the server's answer, not the model's guess. A dry-run that recomputed each
  outcome would be a second implementation of every core's rules (saturation, merges, the
  fallback, the ★ fold, the caps) that drifts the first time one changes; running the real core
  on a transaction that is never committed gives the real answer by construction, and the only
  new seam is "take any connection" (the cores' `_in` / `_on` forms — a pure widening, REST
  unchanged). The costs, accepted: every read and write on the path must go through that
  transaction (a pool read would miss its writes, or deadlock on SQLite's one connection),
  side effects outside the transaction (analytics bumps, the assistant snapshot) are skipped by
  hand, and an id the rolled-back insert drew must never reach the answer.
  - *A savepoint per item, so a preview's per-item outcomes are the real call's.* The real
    holdings cores, and the deck move and printing swap, open their own transaction per item (a
    refused item rolls back alone, the rest apply); opened on the preview's transaction, each becomes a savepoint, so
    the same item is refused for the same reason and a later item still sees an earlier one's
    write (two removals of one card compose, A→B then B→C chains). One flat transaction would
    let a refused item's partial write leak into the next item's answer.
  - *The imports are plan-only.* `import_collection` and `add_deck_to_collection` are the
    reconcile engine, whose plan is a pure function of the parsed rows and the current counts —
    so the preview stops before `apply_plan` (`collection_import::Apply::Preview`) instead of
    applying a 2,000-row plan only to undo it. Only the existing-★ fold, which the plan is
    computed against, writes; it runs in a short transaction rolled back after the counts read.
  - *A link import refuses `preview`.* A link import is a background job that fetches from the
    provider (one import at a time across the server, against the provider's rate limits); a
    preview would spend that fetch and a queue slot for an answer the user then has to wait
    for, and the real import would fetch again — the data could even change in between. The
    tool refuses it before the charge, the job or the fetch and says to paste the export
    instead; `import_deck` with a link refuses for the same reason (one provider fetch spent
    for nothing).
  - *`create_deck` is left out.* It writes the deck (through `create_deck_for` /
    `copy_precon_into_decks` / `deck_from_opening_for`, each committing on its own) before its
    `cards`, by design (a deck tool call is not one transaction, above); previewing it needs that
    whole sequence on one transaction, i.e. widening those cores and the `insert_deck_with_cards`
    seam too, for a tool whose outcome is mostly its arguments. Out of the first set.
  - *A write tool refuses an argument it does not declare; a read tool ignores it.* The
    instructions and the previewable tools' closing sentences tell an assistant to send
    `preview: true` before asking for confirmation, so
    an assistant will send it to a write tool that has none — and serde, which drops unknown
    keys, would turn that dry run into the real write (a deletion, a publish). Refusing every
    undeclared key on a write (`server.rs` `refuse_undeclared_arguments`, keyed off the
    advertised schemas) costs a client that pads its calls an error it can read and fix; on a
    read the same stray key changes nothing, so reads stay lenient rather than break a sloppy
    but harmless client. The check stays top-level, except inside a `play_action` move, which
    serde closes (`deny_unknown_fields`): there an optional field's absence is a *different*
    table move — a misspelled `facedown` exiles the card face up, for everyone to see, with no
    undo — so the stray key costs a `-32602` instead.
  - *`change_card_printings` is previewable beyond the issue's list,* because it shares
    `CARD_CONFIRMATION` with `add_cards` / `remove_cards` — one sentence cannot say "preview
    first" for two of the three tools it closes.
- **A preview holds its transaction for its length — measured, and small** (issue #774's open
  question: "SQLite holds its write lock for the length of a previewed transaction"). On SQLite
  the pool is **one** connection (sea-orm's default; `db.rs` sizes only the Postgres pool), so a
  rollback preview holds the app's only connection — every other request's DB work queues
  behind it — and, from its first write, SQLite's writer lock, for the whole preview, where the
  real call commits item by item or step by step. Measured on a file-backed WAL database (debug build, the
  `#[ignore]`d `measure_preview_lock_hold_on_file_backed_sqlite` in
  `security_tests/mcp_preview_holdings.rs`, a separate connection looping `BEGIN IMMEDIATE`):
  a 2,000-row `import_collection` preview took 83–149 ms wall and kept a writer waiting at most
  ~8 ms (plan-only: the lock is held only for the ★-fold window), against 200–470 ms and a
  104–431 ms writer wait for the real import; a 50-item `add_cards` / `remove_cards` preview held
  the writer ~35–80 ms (behind the real call's per-item transactions a writer waited ~7 ms at
  most);
  `add_deck_to_collection`'s preview 31–58 ms wall. That is the same order as a real write and
  bounded by the tools' caps (50 holdings items, 100 deck items, one deck's restore), so no
  separate budget or timeout was added; on Postgres a preview holds one of the pool's
  connections and the rows it wrote, as a real write's transaction does.
- **Exports are bounded pages, not streams.** The REST card export is an uncapped streamed
  download, which an MCP result (one JSON body read by a model) cannot be. `export_holdings`
  and `export_deck` return a page of up to 500 rows with `next_page`, each page importable on
  its own (a CSV repeats its header, a deck page restates its section), and a filename marked
  `-part-N`. `holdings_export_page` is the drain's own two-phase read bounded to one page, so
  the "never hold a connection while awaiting anything but the DB" rule holds; paging is by
  offset over a fresh read, so an edit between pages can shift rows — accepted for a one-off
  export. `export_holdings` charges Analytics on every page, as REST charges every export
  request.
- **`get_buy_list` rebuilds the TCGplayer Mass Entry link server-side.** REST returns rows and
  leaves the store links to the SPA (`lib/bulkBuy.ts`). An assistant has no SPA, and asking a
  model to percent-encode a few hundred rows under a byte budget invites a broken link, so the
  tool builds the same link in Rust — a mirror the invariants pin to `bulkBuy.ts`. MTG Mate's
  paste list is not built: its rows are name + quantity, which the assistant can write itself.
- **Prices stay USD; `get_account` hands over the rate.** Every tool returns USD (`usd`,
  `usd_foil`, `usd_etched`, `*_usd`), as REST does — `get_card`'s `eur` (Cardmarket's own euro
  price) and `tix` (Magic Online tickets) are the only non-USD figures, and `get_account`'s
  description says never to convert them (the instructions only say "USD unless a field says
  otherwise") — and the user's display currency is applied at the edge — in the SPA, and for an
  assistant by `get_account`'s `currency` + `usd_rate` (+ `rate_as_of`). Converting inside
  every tool would fork each price-bearing projection (cards, products, decks, holdings,
  analytics, buy lists, alerts) on a per-user setting, make one tool's answer differ by who
  asks, and put a non-USD figure beside the USD-only alert thresholds; one rate the assistant
  applies keeps every tool's output stable and the conversion in one place, as the SPA's is.
  Only the user's own rate is returned, not the table: a USD user then needs no rate feed at
  all, and an unavailable feed is a `null` rate with a quote-USD note — the SPA's own
  fallback — never a failed call. `get_catalog_info` is the companion "how current" read: the
  card import's status and provider timestamp (the `/status` route minus its free-text
  `detail`) and the newest price snapshot dates.
- **Deliberately not exposed.** Writing account settings (username, email, password, currency
  and display preferences — `set_sharing` says to choose a username in the app; the username,
  handle and display currency are **readable** through `get_account`, the email never); API keys and
  OAuth grants (an MCP credential must never mint or revoke credentials); the price-alert
  **channels** and release heads-ups (above) and test notifications; the online table **as the
  user** (their own seat, hosting, starting or closing a room — the assistant only ever plays a
  seat of its own, below); card scanning (an image upload);
  managing a paired printer and printing a raw raster (§ Thermal printers);
  absolute quantity sets (every count change is a delta — no tool "sets" a count); a deck
  diff against a public deck; and every MCP protocol feature beyond `tools`, `prompts` and the
  caller's own decks as `resources` (no other resources, no sampling, subscriptions,
  list-changed notifications or SSE — next bullet). Each omission keeps the consent wording
  honest and the credential's blast radius inside the user's library and their own public pages.
- **Prompts and deck resources — a narrowed cut, not the full protocol.** Six static prompts
  (`mcp/prompts/`) package the multi-tool workflows users ask for (upgrade a precon, tune a mana
  base, review, cheapen or finish a deck, game night), and the caller's decks are resources
  (`tcglense://deck/{deck_id}`, `mcp/resources.rs`) a user can attach instead of asking the
  assistant to fetch one. Neither adds a power: a prompt is text (rendering one reads nothing,
  and its arguments are sanitised, capped, quoted data), and a resource read is the `get_deck`
  tool's own core and output type, so the consent wording needs no change. The rest was left
  out on client support: at the time of writing, prompts and user-attached resources surface
  in Claude (claude.ai, Claude Code) and Gemini CLI but not in ChatGPT, VS Code Copilot dropped
  them from current sessions, no client was found that surfaces resource *templates*, and only
  some let the model read a resource on its own. Card, precon and set templates would be new
  URI-parsing surface, mostly unreachable, duplicating tools that every client can call — so
  those reads stay tools, the one template is the deck's, and `resources/list` is the first
  100 decks (no cursor), never the catalog. With no stream to notify on (stateless JSON), the
  capabilities are bare: no `listChanged`, no `subscribe`.
- **The life counter is exposed, but life changes skip the per-call confirmation.** A user
  at the table says "I'm at 34" or "Sam took 5 commander damage from me" a dozen times a
  game; an assistant that answered each with "shall I record that? (yes/no)" would make the
  feature unusable mid-game. So `change_life` and `undo_life_change` are the one carve-out
  from "confirm every change": the user's own statement *is* the instruction. It is safe
  because each change is one recorded event that `undo_life_change` (or the SPA) can take
  back, nothing outside the game moves (no cards, no other game), and the assistant may only
  act on a change the user explicitly stated — never one it inferred or guessed, asking when
  the player, counter or amount is ambiguous, and reporting the resulting totals so a mishear
  is caught at once. `start_life_game` and `finish_life_game` keep explicit confirmation:
  starting seats decks and commanders the user should see before play, and finishing is
  irreversible — a finished game's result, life totals, players and history are frozen (only its
  name, format and tracked counters stay editable) and it feeds every seated deck's win/loss record,
  so a wrong winner can only be fixed by deleting the game (`delete_life_game`, or the SPA).
  Card writes keep it too: a wrong printing or count is quiet, lasting damage to the
  collection's value. The management writes (editing a game's header, deleting a game, adding,
  editing, removing and reordering players) confirm first as well: they are structural edits a
  user asks for once, not the mid-game stream the carve-out exists for, and two of them cannot
  be undone.
- **Playing against the assistant: a seat of its own, owned by the account — not a seat
  token in the model's context.** The table authorizes everything by seat token because a seat
  may belong to nobody. Handing that token to the model was rejected: MCP is stateless JSON,
  so the token would ride every call through the conversation (and its logs, and whatever the
  client keeps), and a leaked token is a seat anyone can drive. Re-using the user's own seat
  was rejected harder: the account lookup that re-takes a signed-in player's seat rotates its
  token, so the assistant joining would knock the user's browser off their own chair — and the
  user's seat sees the user's hand, which is exactly what the assistant must not. So an
  *assistant seat* is a separate chair with `assistant_user_id` set and `user_id` NULL: every
  existing account lookup is blind to it by construction, its token is minted and thrown away,
  and a tool resolves *room code → the caller's assistant seat*. Who may bring one is the least
  surprising rule — an account that hosts the room or already sits at it — so a code alone
  never drops an assistant into a stranger's room, and "not yours" reads the same as "no such
  room". One per account per room keeps "which seat is mine" a single answer.
- **The play carve-out: the user's request to play is the instruction for every move.** A game
  is dozens of moves a turn; "may I tap this land? (yes/no)" would make it unplayable, and the
  user asked for an opponent, not a clerk. So the four play writes are a second carve-out, as
  narrow as the first: joining, loading a deck and leaving happen only when the user explicitly
  asked to play in that room (naming its code, and the deck they chose — or the assistant
  asks), and after that, moves **at the assistant's own seat in that room** need no per-move
  confirmation. It is safe for the same reasons the life carve-out is: the engine confines a
  seat to its own cards, life and counters (it cannot touch the user's), nothing outside the
  table moves (no collection, no deck, no record — a finished table feeds nothing), and every
  move is in the log the user is watching live. `get_play_table` is the read; the writes keep
  `isError` for a read-only credential like every write, and none takes `preview` — a game
  move "previewed" is just a move. Host verbs stay with the human host in the SPA: starting
  needs the host's socket, and `set_active` / `end_game` are never offered to an assistant.
- **No push, so a bounded wait on the table — not polling, not a stream.** MCP's stateless
  JSON transport cannot deliver the opponent's move, and a model polling a read every second
  would burn the user's per-user budget (300/min shared with their app session) and their
  tokens. SSE / a session stream was rejected for the reasons the endpoint is stateless at all
  (the CDN, no session store). So `get_play_table` takes `wait_seconds` (≤ 45 s, a refusal
  above that, not a clamp): it sleeps on a `tokio::sync::watch` the registry bumps wherever it
  already fans a change out to the sockets, holding no database connection and no lock, and
  answers the moment its condition holds. An idle `your_turn` wait then costs one call per
  45 s of General budget; a `change` wait costs one per move and a `your_turn` wait one per
  chat line — still bounded by what the humans do, never a poll. **Why 45 and not 60–120:** the transport is JSON-only with no
  keepalive bytes, so a parked request looks idle to everything on the way, and 60 s is a
  whole family of defaults it must stay clearly under — the MCP TypeScript SDK's default
  request timeout, nginx's `proxy_read_timeout`, an AWS ALB's idle timeout (Cloudflare's 100 s
  is looser) — while the server itself has no request-timeout layer and Caddy's
  `reverse_proxy` sets none. A wait that a deploy cuts (the API has no graceful drain) is a
  failed call the assistant retries, the same as at 20 s. **Why a slim answer and
  `your_turn` rather than a stream or push:** clients don't wake a model on a server
  notification and the endpoint is stateless, so the only way an assistant plays a whole game
  is to stay in one reply looping on tool calls — and what made that impossible was cost, not
  latency: every poll and every move answered the whole table (~5k tokens). So `detail:
  "summary"` answers turn, seat headers and new log lines (`after_log_id`), a move's summary
  adds just the cards it changed (the seat's own patch), and `wait_until: "your_turn"` sleeps
  through the opponent's ordinary moves instead of waking on each — one cheap call per 45 s
  of the user's turn. **Why chat wakes a `your_turn` wait:** the table doesn't enforce Magic's
  rules, so on the user's turn the assistant may need to act (declare blocks, respond) and has
  no way to know it; a line typed in the table chat is the user's explicit "your attention,
  please" — the assistant's own chat and every ordinary move don't count. A `your_turn` wait
  that names neither `after_log_id` nor `since_version` answers at once on a table: the
  caller has never seen it (the host may have started between its lobby read and the wait),
  and sleeping through the opening hand is worse than one extra read. The flip side — a
  finished game or an out seat makes every `your_turn` wait answer at once — is handled by
  wording (stop waiting then), not by a server-side sleep that would hide the end. **Why `full` stays
  the default:** omitted arguments keep today's answer, and the whole board is what a model
  must read before planning its turn — the summary is a deliberate opt-in for the loop between
  those reads. `change` stays the default wait for the same reason. Presence follows from the same constraint: there is no disconnect to
  observe, so an assistant seat is lit by its first read or accepted move after the table is
  built or rehydrated (through `engine::set_connected`, like any arrival) and never dimmed —
  honest about "it has been here", silent about "it is still here", which the badge says
  instead (so the SPA draws no offline mark on an assistant seat, lobby or table). A refused
  move marks nothing: presence is set after the move, as its own version and patch, rather
  than before it — one extra patch on the first accepted move, in exchange for "a refused move
  changes nothing" holding without exception. Two follow-ons keep the wait cheap and sound:
  **one wait per assistant seat** — a newer wait ends the older at once (rather than the
  second answering immediately, which a client retrying a timed-out call would turn into a
  tight loop) — so one credential parks at most one request per room it plays in, however many
  it sends; and a wait **ends early** when the room is closed or evicted (both notify), so it
  never sleeps out its forty-five seconds on a room nobody writes to.
- **A game's cost is its round trips: batch the moves, settle the wait, send text once — and
  stop there.** An assistant re-reads its whole context on every MCP call, so what a game
  costs is the *number* of calls, not their size: one cast was seven (five taps, the move, a
  chat), a turn's start three, and a wait on its own turn woke once per point of life the user
  tapped off. Three changes, each the smallest that removes a class of calls. **`actions`**
  (≤ 20) makes several moves in one call — charged move by move to the seat's copy of the
  socket's own bucket, so it saves round trips and never rate (the HTTP limiters charge a call)
  — under one table lock, each move through the very
  choke point a socket's takes, so the engine and the sockets see exactly the moves they would
  have seen one call at a time (each its own version, log line and patch). The log line each
  move writes is why the description demotes chat to "what the log can't say". **A peek only
  last:** what follows a look depends on what it shows, and an answer carries one peek under
  one cap. **`settle_seconds`** (≤ 15) keeps a wait whose end has come going until the table
  has been quiet that long — a burst of the user's taps is one answer — inside the same
  bounded wait. **Rules text once per distinct card face per table (or move summary), never a
  basic land's** (a peek is separate and carries each card's text),
  and `card_text: false` for a re-read: the fourth copy of a creature and every
  "({T}: Add {G}.)" were the bulk of a full read. **Deliberately not done:** *an auto-pay
  `cast`* — the table enforces ownership, not Magic's rules, and doesn't know what mana a land
  makes (a dual, a Treasure, a cost reducer, a land that taps for two); solving payment would
  make it a rules engine that is sometimes wrong, so the supported form is the assistant's own
  taps plus the move, batched. *A longer wait than 45 s* — the cap is the 60-second request
  timeouts on the way (the MCP SDK's, nginx's, an ALB's) over a JSON-only transport that sends
  nothing while it waits; a settle lives inside it, never past it. *An atomic batch* — the
  engine isn't transactional and each move must reach the sockets as its own versioned patch
  the moment it lands (a socket can't be told "never mind"), so a batch stops at the first
  refused move and keeps the ones before it, saying where it stopped (`applied` / `refused`);
  only a batch whose first move is refused is an `isError`, exactly as a single refused move
  is — the same "no call is atomic as a whole" the deck tools state. *No new engine actions*
  and *no board-diff read* (a "what changed since version N" read): the moves a batch makes are
  the engine's own, and a summary's changed cards already say what one call did.
- **An assistant's activity is activity, for eviction.** Before assistant seats, "no socket
  for ten minutes" meant "nobody can write here", so persist-then-drop was safe. An assistant
  writes and reads with no socket, so the idle clock now also restarts on every assistant
  read, move and wait (and a wait in flight is never idle), the removal re-checks under the
  map lock with the table lock *tried* (a locked or dirty room stays), and an assistant's
  handle is re-validated under the table lock like a socket's is at `register` — the
  alternative, keeping rooms in memory while any assistant seat exists, would leak every
  abandoned game. Checking under a *tried* lock rather than awaiting it keeps the one lock
  order (table → map on the assistant path) deadlock-free; the cost is that a room locked at
  the instant of the sweep waits one more tick (2 s) to be evicted.
- **Existing grants pick up the life tools without re-consent; no new scope.** The repo
  owner's call: tracked games are low-stakes records the user dictates; a `read write`
  REST/API-audience grant already covers the whole life counter; and a separate `life` scope
  would mean a second consent step and a scope vocabulary for every future tool family. So an
  MCP grant's `read` / `read write` decides as it always did — a read-only connection can list
  and read games and is refused every write — and the consent page's MCP wording
  (`web/src/lib/oauthConsent.ts`) is updated going forward to name the life counter.
- **A seat's deck is a `deck_id` from `list_decks`** — the one way an assistant names a deck.
- **The life reads page; they never just truncate.** REST hands the SPA a game's whole
  history and up to 200 games at once; an assistant's answer must stay small, so
  `list_life_games` (`limit` 1–20), `get_life_game`'s history (30 changes) and
  `get_deck_records` (50) are bounded pages — each with an exact total and a "more" flag
  (`page`, `history_page`) rather than a dead-end `truncated`, because `undo_life_change` takes
  any `event_id` and a change the assistant can't see is one it can't undo. History pages count
  back from the newest (page 1 = the latest 30, oldest of them first); the game list pages
  through the core's own `offset` over the same `started_at, id` order REST uses, with the
  total from one shared filter (`count_sessions_for`). The writes that answer with a game only
  ever return its newest page — a write's answer is a confirmation, not a reading tool.
- **The life counter's management is exposed; layout and rotation are not.** Deleting a game,
  editing its header (name, format, tracked counters) and adding, editing, removing and
  reordering seats are exposed, each behind explicit confirmation (`delete_life_game` and
  `remove_life_player` say they cannot be undone, and a deleted finished game leaves its decks'
  records). Still **not exposed: layout and rotation** — pure SPA presentation for a device on a
  table. `update_life_game` takes no `layout`: changing a started game's layout through the
  REST `PUT` does not re-rotate its seats, and the stored rotations override the layout's
  defaults in the SPA, so an assistant changing it would leave tiles facing the wrong edges
  with no rotation tool to fix them (the SPA itself never edits a started game's layout).
  `add_life_player` takes the layout's default rotation for the new position, and
  `update_life_player` — a patch over the seat `PUT`'s full replace — always resends the stored
  rotation, so an MCP edit never re-seats anyone; a seat's starting life is not editable either
  (REST's seat `PUT` does not take it; a wrong total is corrected through the life change).
  `start_life_game` never takes a layout or rotation:
  a new game, or a rematch given a new seat list, gets the default layout for its player count
  (the tool states it explicitly for such a rematch, since the core would otherwise inherit the
  source's — a 4-seat `pinwheel` on two players is a table the SPA never offers); a rematch that
  copies the seats keeps the earlier game's layout and rotations.
- **No CORS on the MCP and OAuth client endpoints, so no browser-based clients.** Beyond the
  app-wide Vite dev-origin allowance (`router::cors_layer` admits `http://localhost:5173` on
  every route), nothing lets a page on another origin read them. `CORS_ALLOWED_ORIGINS` (the
  packaged app's origins — see [Cross-origin access](#cross-origin-access-cors)) deliberately
  skips `/api/mcp`, OAuth discovery, registration, token and revocation, so a page on any real
  origin can't call those endpoints. Every client that matters calls server-side or
  natively (claude.ai and ChatGPT from their servers, Claude Code and the MCP Inspector's CLI
  mode or local proxy as native processes), and none of them sends cookies or needs a
  preflight answered. Opening CORS on the MCP and OAuth endpoints would add a cross-origin
  surface for one use case — an MCP client running in a web page — that nothing ships today.
  The `Origin` validation still admits loopback origins (a local tool that forwards one must
  not be refused), but that is not browser support: without `Access-Control-Allow-Origin`
  the browser blocks the page regardless.
- **No fuzzy name matching yet.** Search is the site's own every-word substring rule (plus
  set codes and collector numbers). An assistant already repairs speech-to-text and
  spelling errors before it calls, and can retry with a shorter query; a server-side fuzzy
  resolver (trigram similarity ranking) is future work if transcripts show it is needed.
- **A collector number beside a word that is exactly a set code is looked up in that set
  only** (the universal search's card leg, which `search_cards` resolves through;
  `shared::WordSets::for_number`). Before, the number arm bound every set the code word named,
  including every set whose name contained it, so `tla 129` matched #129 in Avatar *and* in
  every Ou*tla*ws of Thunder Junction set, and the name order picked an Outlaws card for most
  such lookups. The rule is confined to the set + collector-number spelling: the code word's
  own every-word arm still names its code's set **and** every set whose name contains it,
  because every word must match and a set's name words can include another set's code —
  confining that arm too broke `urza brothers war` (`war` is War of the Spark's code) and
  `phyrexia all will one` (`all`, `one`). The cost: `<code> <number>` can't reach #N of a
  set whose name merely contains the code — spell that set by a name word (`thunder 129`),
  and beside such a word the number may sit in any set either word names (`thunder tla 129`
  is the Outlaws #129). The benefit: a checklist's "set number" spelling is unambiguous.
- **A generous per-IP ceiling (600/min), checked before the per-user one.** Real calls are
  authenticated and capped per user (the General bucket, shared with the user's session and
  keys); the per-IP class only backstops unauthenticated floods. It runs outside the per-user
  limiter on this route (the reverse of the `private` group's order) because the per-user
  limiter costs a credential lookup for a delegated bearer: an over-quota flood of junk
  bearers is refused before any query, and one under the quota costs a single lookup (the
  limiter stashes the miss for the auth middleware). Hosted assistants (claude.ai, ChatGPT) reach the
  endpoint from a small shared pool of egress addresses on behalf of all their users, so a
  per-IP number sized for one person would throttle unrelated users together.

## Thermal printers

`PRINTERS_ENABLED` pairs a small ESP32 receipt printer (58 mm, 384 dots — the reference is
the M5Stack ATOM Printer) to an account so a card's token can be printed — from the SPA, the
REST API or an AI assistant over MCP. The shape of it (`api/src/printers/`, its pairing on the
shared paired-device seam `api/src/devices/` — see [Life-counter devices](#life-counter-devices) —
rules in `invariants.md` § Thermal printers):

- **One renderer, on the server.** A card print is the card re-set for the strip (name and
  cost, the art dithered, type line, rules text, P/T, a set line) — not a shrunken card image,
  which turns rules text to mush at 384 dots. That layout is rendered in exactly one place,
  `api/src/printers/render/`, and every door uses it: the SPA's print dialog (its preview is a
  `GET /api/printers/preview` of the exact raster), `POST /api/printers/{id}/print` for API
  keys and OAuth apps, and the MCP `print_card` tool. The browser only paints the bytes it is
  sent. Why one renderer and why there: an API client or an assistant cannot compose a raster,
  so the server had to render anyway; keeping a second (canvas) renderer for the SPA would mean
  two implementations of one layout drifting apart in fonts, wrapping and dithering, and a card
  printing differently depending on who asked — so the browser one was removed. The ESP32 can't
  do it either (fetch, decode, scale and dither a JPEG and lay out text in a few hundred KB of
  RAM). The costs: the preview is a network round-trip (memoised per card version, so the
  print right after it does not render again), the API binary carries ~390 KB of fonts
  (static Inter instances and a Mana symbol subset, OFL, `api/assets/fonts/`) and a rasteriser
  (`ab_glyph`), and every print spends server CPU (a few milliseconds of layout and dithering,
  on the blocking pool, at most four at once) and one art fetch — which is why the card print
  rides the per-user Import class and its preview the Analytics class. The art comes through
  the image cache's own lazy per-card path (`card_art_crop`, the image proxy's fetch) — one
  card on demand, exactly what a card page view does, never a bulk image path (`invariants.md`
  § Images); an art fetch that fails prints the card text-only rather than failing the print.
  Text is measured without kerning (the embedded instances carry no GPOS) — a print's spacing
  is a touch looser than a browser's, invisible at 203 dpi.
- **Slips: hard-coded helper wording, text only, through the same renderer.** The tabletop
  helpers (The Monarch, The Initiative, Day/Night, City's Blessing, The Ring) are fixed text in
  `printers::slips`, not token cards resolved from the catalog: they print on any instance
  whatever its catalog state (a dummy or half-synced catalog, a game without those printings),
  Day and Night go on one strip (the catalog has them as two faces of one helper card, but the
  slip wants both sides at the table at once), and the wording is reviewed once against the
  vendored CR rather than inherited from whichever printing the catalog picked. The cost: a
  wording change is a code change. Slips are text only by design — a helper or a typed token has
  no art to fetch — so a slip is a `PrintPlan` with no art slots through the one renderer (no
  second layout, card output untouched) and needs no memo. A custom token is the user's own
  text, cleaned and bounded, refused when too long like a card, never truncated.
- **The slip preview rides General, unlike the card preview.** The card preview is Analytics
  because it fetches art and renders a card; a slip preview fetches nothing and touches no DB —
  a few milliseconds of CPU already bounded by `RENDER_LIMIT` — and the SPA re-previews as a
  custom token is typed, which Analytics' 30 a minute would starve. Measured (release, the
  ignored `slips::tests::slip_render_timing` probe): about 1.5 ms for The Ring and under 2 ms
  for the worst custom slips (every field at its cap — wide letters, 500 characters of
  symbols, or 45 short lines stepping down to compact), so even a full General burst on one
  account is well under a second of one render permit. The slip *print* is Import
  like the card print: paper comes out.
- **The slip is an MCP tool; its catalog and preview are not.** `print_slip` puts the helper
  ids and the custom token's bounds in its own schema, read off the core's constants, so a
  separate "list the slips" tool would only cost a call and tool-list bytes. The preview is a
  raster, which a model can't usefully read or show; the user confirms the slip's words instead.
  A helper's wording is fixed server-side and not in the tool list (about 1.5 KB of prompt text
  on every connection), so there the user confirms which helper. The test page, the job list and the
  cancel are tools too: "is it working?", "did it print?" and "stop that one" are what a user asks
  next.
- **The raw raster is not an MCP tool.** A model cannot usefully author 48 bytes × 1,600 rows of
  bitmap, and the user could not confirm what such bytes would print — the confirmation every
  print rests on would be empty. API clients have the REST route.
- **The raw-raster upload stays, for API clients.** `POST /api/printers/{id}/jobs` takes an
  already-packed 1-bit raster (an API client's own artwork or label) and the server validates
  and relays it byte for byte, never interpreting it. The cost: the request body is up to
  ~100 KiB (that route alone gets a 128 KiB cap), and a raster is device-specific (fixed 384
  wide).
- **Delegated credentials print, but never pair.** Printing is ordinary account use, so an API
  key or an OAuth app (and the MCP tools) may list printers and print — the consent page says
  so, only on a deployment that runs printers. Pairing, renaming and unpairing stay
  session-only: they decide which physical device holds a credential for the account, which is
  not something an app acting for the user should change. The MCP printer writes have no preview
  and no carve-out: the preview the SPA shows is the REST preview, and an assistant must show the
  user the card or slip, printer and copies and get a yes, because paper cannot be un-printed.
- **Device code flow, not a password or an API key on the device.** The printer has no
  keyboard; typing account credentials onto it is out of the question and a pasted API key
  would be a full-account credential sitting in a cheap device's flash. Instead it shows a
  short code the user approves while signed in (RFC 8628's shape), and gets a token that can
  only read and acknowledge **its own** jobs. A stolen printer leaks nothing but that queue;
  unpairing (or a password reset) kills it at once.
- **The token is delivered exactly once — a lost response strands the printer.** The token
  is minted in the one `/token` response that spends the pairing, and only its hash is
  kept. Re-serving it on a retry would mean storing the plaintext (or a recoverable form)
  for a window, which is the thing every credential store here refuses to do. So if that
  response is lost in transit the device never learns its token; the user sees a printer
  that never comes online, unpairs it and pairs again. Rare (one small response over a
  LAN/Wi-Fi link) and recoverable by the user, which beat a plaintext-at-rest window.
- **Delivery is at most once, never at least once.** The claim marks a job `sent` in the
  same statement that hands it out, and nothing ever re-queues it. A printer that crashes
  mid-print leaves the job `sent` (or reports `failed`), and the user presses print again.
  At-least-once (a lease that re-delivers an unacknowledged job) would double-print tokens
  whenever an ack is lost, and paper waste is worse than a missing print the user can see.
- **Jobs expire after 10 minutes in the queue.** A print is an interactive action ("print
  this now"); a token appearing an hour later, when the printer comes back on, is a
  surprise. So the claim itself refuses stale jobs, independent of the prune.
- **A long poll on an in-process `Notify`, plus a 5 s re-check.** The device long-polls
  `jobs/next?wait=25` instead of hammering a short poll, so a print starts within a moment
  of the click without a socket (a WebSocket client on the ESP32 would be more firmware for
  no gain at this volume). The wake-up is per process; rather than add a cross-instance
  pub/sub, every waiter re-checks the database every 5 s, which bounds the delay on a
  multi-instance deploy at a few seconds and costs one indexed query per waiting printer.
  No DB connection is held while waiting.
- **Pairing and job routes are per-IP limited, not per-user.** A device has no user bucket
  (its token is not a delegated credential and the per-user limiter never resolves it), and
  pairing happens before there is an account to key on. The pair route writes a row per call
  and gets a tight class; the token poll and job routes are sized for several printers
  behind one NAT. Code guessing on the signed-in approve is bounded by the 40-bit code, the
  10-minute life and both limiters.

## Life-counter devices

`LIFE_DEVICES_ENABLED` pairs a physical life counter (a small table device with a knob — the
reference is the Guition JC3636K718C knob display: a round touch screen, a knob that only
turns) to an account so it can list, start, read and change the account's life-counter games. It is the second **paired-device kind** after the thermal printer
(rules in `invariants.md` § Life-counter devices, wire contract in `api-contracts.md`). The
calls made, and what each costs:

- **The printer's tables, generalised in place — not sibling tables.** `printers` became
  `paired_devices` and `printer_pairings` became `device_pairings` (`printer_id` →
  `device_id`), each with a `kind` column; existing rows are `printer`. Renaming kept every id,
  so a printer's `printer_id` on the wire, its jobs' foreign key and its token survived with no
  data copy, and a third kind is an enum variant, not another rename ([card displays](#card-displays)
  became it, adding only a table for their own state). Sibling
  `life_devices` / `life_device_pairings` tables would have duplicated the whole pairing
  machinery or forced it generic over two entity types. The cost: every query must name its
  kind, or a printer list shows a life counter and a life token resolves on a printer route —
  answered three ways at once: a per-kind token prefix checked before any lookup, `kind` in every
  lookup that resolves or lists a device, pairing or code in the one module that queries the
  tables (`devices/`), and a source-scan test that fails on a query anywhere else; plus
  cross-kind security tests. The deliberate exceptions are the every-kind sweeps (the password
  reset's `store::revoke_all_for_user`, `prune::run`) and deletes keyed by a device id `unpair`
  has already kind-checked — a reset must unpair every kind.
- **A `change_id` reused on two games at once is caught by the unique index, not a lock.** The
  `change_id` lookup runs under the *game's* write lock, but the index is `(device_id,
  change_id)` across every game, so two concurrent requests from one device reusing an id on
  two games (Postgres, or several instances) can both miss the lookup. Rather than take a
  per-device lock on every tap, the loser's unique violation is mapped to the contracted `422
  change_id_reused` (`life_devices::changes::insert_on`) after its transaction rolls back —
  nothing is applied twice; only the error shape needed fixing.
- **The version is a content digest, not `updated_at` or the newest event id.** A device must
  tell "changed" from "unchanged" across instances. `updated_at` ties and skews between
  instances and moves on edits the device doesn't show (commander damage); the newest event id
  goes *down* on an undo and misses a rename; a stored counter needs every writer to bump it. A
  SHA-256 over the device's own view of the game changes exactly when that view does, on any
  instance, with no writer discipline. The signals the life cores fire after their commits only
  buy latency (the poll re-reads every 5 s anyway). The cost: each poll check re-reads the game
  (two small indexed queries), and the versions are unordered, so a device can't tell which of
  two answers is newer — the contract has it discard a poll answer older than a write it adopted.
- **`change_id` + a table, not in-memory dedupe and not "absolute totals".** A knob turn is sent
  as a delta (so changes from the app, an assistant or a second device compose instead of
  overwriting each other), which makes a retry after a lost response dangerous: it would apply
  twice. The device freezes each coalesced change with an id and resends it verbatim; the server
  remembers `(device, change_id)` for 24 h in `life_device_changes`, looked up and written in the
  adjust core's own transaction under the session lock, so apply + remember are atomic and the
  answer survives a restart and a multi-instance deploy (an in-process map would do neither).
  The cost: one extra indexed read and insert per device write, a prune, and a 24 h horizon the
  firmware must respect (it drops a change unsent for 12 h). The SPA still doesn't retry a failed
  tap commit — it has no idempotency key, and adding one there is a separate change.
- **Long polling, not a socket.** The device holds one HTTP long poll (≤ 25 s) and writes on a
  second connection — the printer's precedent, trivial on an ESP32's HTTP client, through any
  proxy, and multi-instance-safe through the 5 s re-check. A socket would need the play table's
  registry machinery for a device that changes a few numbers a minute.
- **Twelve per account.** One unit per seat of the life counter's largest table (12 seats), so a
  pod can give every player a dial; printers stay at 5. Counted per kind.
- **Life only, no undo, no finish, no counters (v1).** A knob is good at "−3"; undo needs a
  history list, finishing needs a winner picker, commander damage needs a source — all better on
  a phone. The device's view omits what it can't change, which is also what keeps the version
  from moving on things the device doesn't show. The game slug is fixed to `mtg` server-side
  (the reference firmware's only game); a `?game=` is reserved.
- **Plain-words printing is the counter's alone.** A small round screen has no keyboard and no
  assistant of its own, so there the server pays for one. Someone at a browser can already say
  "print two treasures" to their own assistant over MCP; a second, server-paid way to do that in
  the app is deliberately left out.
- **The print assistant is a tool loop, not one prompt that answers in JSON.** Asking a model
  for structured output in one shot is cheaper and faster, but it can only name what it already
  remembers: it invents card ids, misses new sets, and can't know what "the token my commander
  makes" is. Letting it search the catalog and read the user's decks — the same tools that work
  well over MCP — is what makes a loose request land. The final answer is still structured:
  `propose_prints` is a tool whose input the server checks, and a bad one goes back to be
  corrected.
- **It proposes and the person prints.** Paper can't be undone, a request can be misheard, and
  decks and card text are other people's words in the model's context. With no print tool, the
  worst a confused or manipulated answer can do is show a wrong proposal. The cost is one more
  press.
- **Its spend caps fail closed, unlike every other limiter here.** The rate limiters protect
  capacity, so an outage of Redis should not take the site down with it; these protect a bill, and
  an unreadable budget must be treated as spent. They are fixed windows on UTC days rather than a
  smooth rate, because "30 a day" should mean 30 and be explainable; without Redis they are per
  process and start over on a restart. An operator who wants a hard ceiling sets one at the
  provider too.
- **Only raw PCM is taken.** It is what the device has, and speech is billed by duration: with one
  uncompressed format the byte cap is a length cap, and no container parser runs over untrusted
  input.
- **The assistant has its own card search.** The MCP server's compact rows suit an assistant that
  shows links and prices; here a dozen tokens called "Bird" must be told apart by size, colours
  and text, and links are dead weight. A second small tool over the same filter is cheaper than
  widening every MCP answer.
- **`PRINT_ASSISTANT_MODEL` has no default.** Models are retired on their own schedule, and a
  baked-in id would break (or change the bill) long after anyone looked at it. The speech model
  does have one, since it affects neither what is looked up nor what is proposed.
- **The assistant is all or nothing at boot.** Without printers, counters or either service's key
  it could do nothing, so the server refuses to start and names the missing setting, instead of
  running with a switch that is on and has no effect.
- **What leaves the server.** The request, the seats' names and decks of the life game it was
  asked at, and whatever the tools look up go to Anthropic; a recording and the names of the
  tokens those decks make go to ElevenLabs. The pairing and devices pages say so. Nothing is
  logged here. The SDK can log request bodies at `trace` under
  `anthropic::http::body`, so don't run `RUST_LOG` at that level in production. ElevenLabs'
  no-retention mode is an enterprise-only option we don't send.
- **Speech is a separate step from asking.** The transcribe route only answers words; the counter
  shows them and then asks, so a mishearing is visible before anything is worked out.
- **A counter may ask for a print, but only confirm what it was offered.** The obvious route
  ("print this card on that printer") would have turned a life-counter token, sitting in a cheap
  device's flash, into a print credential. Instead the server remembers what the assistant
  proposed to that device and the token can only name one of those. The cost is a table
  (`life_device_proposals`) and a ten-minute life. A slip the assistant wrote is stored there as
  its text, because it has no id to store; the clip and the words spoken never are.
- **The proposal is its own idempotency key.** Paper can't be undone and a device's Wi-Fi drops
  answers, so a repeat has to be safe. The job and the stamp that spends the proposal are one
  transaction, after the render: claiming first would be simpler but could lose a print to a
  crash between the two. The cost is that two confirmations at once may both render, and one
  render is thrown away. `job_id` has no foreign key, since a job leaving its queue must not make
  its proposal printable again, and a printed proposal answers for about a day rather than ten
  minutes, so a late retry hears "already printed" and not "expired".
- **Counters paired earlier gain it when the operator turns it on.** Nothing is asked again.
  The new reach is narrow (the owner's own printers, only what was proposed to that device, inside
  the owner's own caps), and a re-approval would need a scope on every device token for one
  feature. The pairing page says it before approval, and the devices page says it to everyone
  else.
- **`no_printer` is read before the budget is charged.** A game and a printer list are read
  first, so an account that could never print spends nothing. Both are small indexed reads behind
  a 30/min class.
- **The web view polls only when the flag is on.** The live game had no background refresh (a
  read in flight could clobber a just-committed total). With a device able to change the game,
  it now re-reads every 5 s — only when devices are enabled on the server, the page is visible,
  the game is active and no tap is pending or committing, and each commit cancels a read in
  flight first. Off by default, so a deployment without devices pays nothing.

## Card displays

`CARD_DISPLAYS_ENABLED` pairs an e-paper device (the reference hardware is the Xteink X3 / X4 /
X4 Pro e-readers) to an account and shows it the card the user last sent. It is the third
**paired-device kind** (rules in `invariants.md` § Card displays, wire contract in
`api-contracts.md`). The calls made, and what each costs:

- **Latest wins, not a job queue.** The printer's queue exists because paper can't be undone:
  every job matters, must print at most once and must never print late. A display is the opposite —
  only the last card matters, drawing it twice is harmless, and "late" is the normal case, since a
  battery device sleeps for minutes to hours. A queue would make it wake up and flip through every
  card sent in between, and a TTL would leave it showing nothing at all. So there is one row per
  display and a version the device compares: no claim, no expiry, no states to get stuck in, and a
  lost response is fixed by asking again. The cost: no history, and two cards sent close together
  may show only the second — which is the point.
- **The intent is stored, not the pixels.** The row says which card; the raster is rendered when
  the device (or a preview) asks. Rendering at send time would need the panel's shape before the
  display has ever reported one, would go stale on a new panel report or renderer fix, and would
  put tens of kilobytes per display in the database for a card that may be replaced before anyone
  fetches it. The cost: the fetch pays for the render (a few tens of milliseconds, memoised, so
  chunked reads and a preview share one), and a provider hiccup surfaces at fetch time as a `503`
  rather than at send time. The device keeps its old image and retries on its next wake.
- **The device reports its panel.** Width, height, grey depth and rotation come on every state
  poll instead of a model table on the server or a setting on the page: the firmware is the only
  party that knows its own framebuffer, a new board needs no server release, and flipping the
  device's orientation simply yields a new version. The raster is in the panel's native scan
  order so a microcontroller copies bytes instead of rotating a framebuffer it may not have the
  RAM to hold twice. The bounds (1600 a side, a million pixels) cap what one poll can make the
  server allocate.
- **The version digests the whole answer.** Any input that changes the pixels the display should
  hold — the revision, the panel, the renderer — changes it, with nothing to bump by hand and the
  same result on every instance. The revision is in there so that sending the same card again
  forces a redraw (the way out of a smeared refresh). The provider re-publishing an image is
  deliberately not: a display redrawing itself, flashing, because a scan was re-uploaded is a
  worse surprise than an old scan.
- **Session-only, no MCP tool (v1).** Sending a card is harmless, but every route a delegated
  credential reaches needs consent wording, OpenAPI and rate-class decisions, and the feature
  earns those once the hardware loop is proven. A later API or MCP door is additive: the core
  (`states::set_card`) doesn't change.
- **The whole card, dithered — no text layout.** The printer re-sets a card as text because
  384 dots of receipt turn the rules text to mush; an e-reader has enough pixels to show the card
  itself. So a card with no image has nothing to show, and is refused at the send (`no_image`)
  rather than given a second layout engine for a rare case.
- **Floyd–Steinberg here, Atkinson on the printer.** Atkinson throws away a quarter of the error,
  which suits a thermal head that bleeds, and is defined for two levels. A display wants its
  mid-greys kept, and the same ditherer at 1 and 2 bits; one multi-level Floyd–Steinberg does both.
  Decoding, resampling, the levels stretch, the render pool and its limit are the printer's.
- **`next_check_seconds` is the server's, 15 minutes.** Every wake costs the device a Wi-Fi
  association; the server can lengthen or shorten that later without a firmware release. Anyone
  who wants the card now presses the device's button, which long-polls for a couple of minutes.

## Rate limiting & anti-abuse

- **Auth anti-abuse (CAPTCHA + rate limiting):** the auth mutation endpoints are
  guarded by Cloudflare Turnstile (`captcha.rs`) and per-IP rate limiting
  (`ratelimit/per_ip.rs`, `governor`). The rate limiters are **in-memory by default**; set
  `REDIS_URL` to back them with Redis so the keyspace is **shared across instances** (a
  multi-instance deploy then enforces one global quota). On a Redis outage the limiter
  **fails open**, degrading to in-memory for that check (rate limiting is abuse
  protection, not authn — CAPTCHA still fails closed). The client-IP
  resolution trusts proxy headers only when `TRUST_PROXY_HEADERS=true`, so behind
  a proxy that env **must** be set or every client keys as the proxy's IP. When it
  IS set, the left-most `X-Forwarded-For` is used, which is only safe if the proxy
  **replaces/strips** any inbound header (an appending proxy lets a client spoof
  the left-most entry); a multi-hop CDN chain would need a trusted-proxy list
  (future work). IPv6 clients are keyed by their **/64** (not /128) so a client
  can't rotate source addresses within its block to dodge the limit.
  CAPTCHA is disabled by default (no `TURNSTILE_SECRET_KEY`); rate limiting is enabled
  but fails open when the client IP is unresolvable (for example in-process tests).
  New signups are closed by default, and an internet-facing server refuses to open
  them without both Turnstile keys, verified-domain email configuration, HTTPS, and
  secure cookies. A production proxy must also set `TRUST_PROXY_HEADERS` safely.
  Login is still not
  account-locked (per-IP only), so distributed credential-stuffing from many IPs
  isn't fully mitigated; the token cooldown (`issue_with_cooldown`, an atomic
  conditional insert) remains the per-user email-issue brake underneath the per-IP
  limit.
- **Per-user rate limiting (issue #168):** the *authenticated* API surface (the
  `/api/collection/*` + `/api/wishlist/*` endpoints + `GET /api/auth/me`) also carries a per-user limit
  (`ratelimit/per_user.rs`'s `UserRateLimiters` + the `user_rate_limit` middleware), keyed by
  the access-token user id rather than the IP, so it caps what a single account can
  do no matter how many IPs it comes from — the per-user complement to the per-IP
  auth limits above. Four classes (`ratelimit/per_user.rs`'s `UserRoute`): a generous
  `general` bucket (reads/edits/batch lookups, ~300/min); a middle `analytics` bucket
  (~30/min) for the whole-collection × full-price-history reads, the whole-holdings
  `breakdown` fold (issue #680, the wish-list twin included) and the CSV export —
  `GET …/collection/{game}/value-history`, `…/movers`, `…/breakdown`, `…/export` — which read
  whole-collection price data (up to O(cards × captured days) for a wide value-history
  window; the movers/cutoff anchors are per-item point seeks since the 2026-07 rewrite —
  §Price history) and are `no-store` (no CDN shields them), so one account
  can't sustain full-history revaluation scans against the weak prod Postgres, while a
  human flipping chart ranges in a burst still fits; a tight `import` bucket (the
  expensive import/CSV-upload endpoints, ~10/min); and a `credential` bucket (~5/min) for the
  one signed-in route that checks the password, account deletion. Over-limit is `429` +
  `Retry-After` + `no-store`. It gates on
  the same `RATE_LIMIT_ENABLED` switch and shares the per-IP limiter's caveats:
  in-memory by default, or Redis-backed via `REDIS_URL` (shared across instances, same
  fail-open posture), and it only engages for a request carrying a *valid* bearer token (an
  unauthenticated / bad-token request has no user to key on and is left to the
  handler's own `401`, so it is **not** an IP-level DoS guard for those routes —
  that would still need the per-IP/WAF layer). Since issue #413 the **per-IP**
  limiter also covers the DB-query public surfaces with generous quotas: the
  catalog reads (search/autocomplete/set/product pages, ~300/min) and the public
  sharing reads + the body-keyed `/owned` POST (~120/min — previously the one
  wholly-unthrottled, uncacheable DB endpoint). The image/icon proxies and the
  import-status poll are deliberately classified out (a legitimate grid page
  fires dozens of art requests; the SPA polls status several times a second), so
  the image routes keep the open posture noted under image caching.

## Slow-request log

- **One WARN line over a threshold, not an access log or a metrics stack.** sqlx logs a
  statement over 1 s, but nothing said which *route* was slow, so a p95 spike could not be
  traced, nor told apart from slow rendering, an upstream call or a wait for a pool connection.
  `SLOW_REQUEST_MS` defaults to the same 1 s, so the two logs read together. The costs, all
  accepted:
  - **No path and no user** means a line says `/api/collection/{game}/movers` was slow, not for
    whom. The log is a place identities should not collect; the SQL log beside it usually
    narrows it down.
  - **MCP calls are invisible to it.** Every tool shares `/api/mcp`, a play-table wait
    legitimately lasts up to 45 s there, and the route template can't tell that from a slow
    search. A slow tool still shows through its SQL.
  - **Time to headers only:** a slow streamed body (an export, a mirrored dataset) is not
    counted, since that mostly measures the client's connection.
  - **Page documents and static files share one label**, `(unmatched)`: they come from the
    router's fallback, which has no template.

## Browser security headers (CSP)

- **The shipped Content-Security-Policy is narrow — `base-uri 'self'; object-src 'none';
  frame-ancestors 'none'` — and deliberately has no `script-src`/`default-src` yet.** It
  is set both by the API's `security_headers_middleware` (`router.rs`) and repeated in
  every deploy Caddyfile, and it stops clickjacking, `<base>` hijacking, and plugin
  embeds, but it does **not** constrain script execution. The token-storage model already
  resists XSS exfiltration (the access token is memory-only; the refresh cookie is
  `HttpOnly` + `SameSite=Lax`), and the SPA is Vue with default output escaping and no
  known injection sink — so a full `script-src` is **defence-in-depth, not a fix for a
  live bug**. It is intentionally deferred rather than shipped blind because getting it
  wrong breaks the app for everyone, and one interaction can't be verified without a
  live prod deploy: **Cloudflare Turnstile** on the auth forms loads
  `challenges.cloudflare.com` script + iframe, so the enforced policy must allow-list
  exactly those origins or *signups themselves break*. The rollout, post-launch: relocate
  the inline theme `<script>` in `web/index.html` to a static file (so no per-build hash
  is needed), then serve — on the SPA's HTML responses only, not the API JSON — a full
  policy (`default-src 'self'; script-src 'self' https://challenges.cloudflare.com;
  frame-src https://challenges.cloudflare.com; connect-src 'self'; img-src 'self' data:;
  style-src 'self' 'unsafe-inline'; base-uri 'self'; object-src 'none';
  frame-ancestors 'none'`), first as `Content-Security-Policy-Report-Only` (which never
  blocks) with a report sink, then flip to enforcing once the report stream is clean.
  The card scanner needs no third-party or `blob:` allowance in that policy: its
  tesseract.js worker, wasm cores, and traineddata are self-hosted and the worker loads
  as a plain same-origin script (issue #451, §Visual card scanner) — so `'self'` covers
  every scanner URL; do **not** re-add `cdn.jsdelivr.net` or `blob:` for it. The policy
  as quoted does still need one addition for the scanner: `'wasm-unsafe-eval'` in
  `script-src`, because OpenCV.js compiles wasm from embedded bytes on the **main
  thread** (under the document's policy). The tesseract cores compile embedded wasm the
  same way *inside the worker* — fine if the CSP header stays scoped to HTML responses
  (a network-URL worker takes its policy from its **own** response, and inherits nothing
  from the document), but the blanket Caddy `header` blocks stamp every response today,
  so either scope them or keep `'wasm-unsafe-eval'` load-bearing for the worker too.
  Apply it at the edge (the four Caddyfiles) and in `spa_headers_middleware`; keep the
  API's narrow policy for JSON. **Not** applied to the Vite dev server (its HMR needs
  `'unsafe-inline'`/`'unsafe-eval'`), so this is a production-HTML concern only.

## Server-rendered page documents and sitemaps

- **Why the API renders documents at all.** The SPA used to answer every URL with the same
  `index.html`: one title, one description, a `200` for anything. Crawlers that never run
  JavaScript (most link unfurlers, several search and AI crawlers) saw the site default on
  every card page, Googlebot only saw the real head after its deferred rendering pass, and
  an unknown id or a typo'd path was an indexable `200` (a soft 404). The document handler
  fixes the three things a crawler reads before any script — the head, a little body text,
  the status — and leaves the page itself to the SPA.
- **A Rust port pinned by a golden fixture, not SSR or prerendering.** Vue SSR would put a
  Node runtime beside the Rust binary in every topology (the combined image is one process)
  and make every view and component SSR-safe and hydration-exact (browser-only APIs,
  vue-query state transfer) — a rewrite of the front end for a few head tags. Build-time
  prerendering can't cover a catalog of hundreds of thousands of card pages whose prices move
  daily. What a crawler needs is small and already pure: one function per page in
  `lib/pageMeta.ts` (the views were refactored onto it), from wire DTOs to tags. Porting that
  module (and the `structuredData.ts` helpers it calls) is a line-by-line transliteration,
  and the shared fixture turns any drift into a failing test on whichever side moved. The
  costs, accepted: two implementations of the wording (a change is TS → regenerate → port);
  `text.rs` has to reproduce JavaScript's string semantics exactly (UTF-16 lengths,
  ECMAScript `\s`, `toLocaleString('en-US')`); and the server builds the head from the DTOs'
  **wire JSON** rather than the Rust structs, an extra serialise/deserialise per render, so a
  renamed wire field degrades to the plain shell instead of a silently wrong head.
- **A summary, not the page.** The body text is a heading, a sentence or two and ≤ 20 links —
  enough for a crawler to read what the page is and follow it into the catalog. Vue's
  `mount` replaces it (no hydration, so no mismatch to keep in step), and it has no client
  twin. It is styled only with classes the SPA already ships, because an inline `style`
  would trip a stricter CSP (§ Browser security headers) and an unknown class would flash
  unstyled before mount.
- **A pure function of the URL, so a CDN can hold it.** Nothing per-viewer reaches a
  document — no cookie, `Authorization` or `Host` is read, absolute URLs come from
  `PUBLIC_SITE_URL` — so one cached copy is right for everyone, and a split deploy strips the
  credentials before forwarding. A `200` is `public, no-cache` + a weak `ETag` rather than a
  `max-age`, because the shell names the current deploy's hashed assets: a document cached
  across a deploy would point at deleted files. The `ETag` is over the rendered bytes, so a
  `304` saves the transfer, not the render — every revalidation still costs the bounded
  catalog lookups, which is what the render cap below is for. Corollary: SEO price copy is
  en-US (`seoUsd`), not the browser-locale `formatUsd` the rest of the app uses — the server
  can't know the visitor's locale, and a head that changed with it would differ between the
  server's HTML and the client's `usePageMeta` for the same URL.
- **No per-IP rate limiter on documents; a render cap instead.** A `429` on a page is
  exactly what a crawler must not get (it costs crawl budget and can drop URLs), and in a
  split deploy every document reaches the API through the web container's proxy hop, so a
  per-IP bucket would key the whole site's traffic to one address and throttle everyone
  together. The DB is protected another way: concurrent renders capped at half the DB pool
  (at least 1, at most 16 — 5 on the default Postgres pool of 10, 1 on SQLite), over bounded
  indexed lookups by the URL's own key; past the cap a render waits its turn, and one 3 s
  timeout covers the wait plus the reads, so a request still queued at the deadline gets the
  plain shell without touching the DB. It waits rather than giving up at once because on a
  small pool (SQLite: one permit) two crawler requests arriving together would otherwise
  leave one with the generic shell — the very page this exists to replace. Half, not all, because a fixed 16 over a
  10-connection pool would have let renders take every connection the API's own requests
  need. A sustained crawl burst therefore
  degrades pages to today's shell rather than queueing on the pool.
- **Fail open everywhere.** The document is the only way into the app, so a `5xx` there is
  an outage for humans to buy SEO for robots. A DB error, a timeout, a saturated cap, a shell
  the template can't parse — all serve the plain shell with a `200`, i.e. exactly the old
  behaviour. The one non-`200`/`404` is the `503` when no shell has ever loaded, and it
  deliberately lacks the `X-Tcglense-Document` marker so a split deploy's Caddy serves its
  own `index.html` instead. Only a **definite** "no such thing" is a `404`; a transient
  failure must never turn a real page into a `404` a crawler would drop.
- **Real 404s, but plain text for a missing file.** An unknown SPA path or a catalog URL that
  names nothing gets the shell with a managed `noindex` and a `404` (the SPA still renders
  its not-found view); a path whose last segment looks like a file gets a plain-text `404`
  — HTML is never the right answer for `/assets/gone.js`, and under `nosniff` a script or
  wasm load of it fails cleanly. The route table has to mirror the client router for this to
  be safe, hence the test that parses `router/index.ts`.
- **What stays client-only.** Listings, browses, searches (including `/rules/{game}?q=…`,
  whose title the client derives from the query and whose canonical collapses onto the
  contents page), authed pages, tools and `/u/…` share pages get the shell as built
  (`Page::ShellOnly`): their content is per-query, per-user or visibility-gated, and none
  is a stable, canonical catalog page. Their later pages are reachable by links instead:
  `CardPagination` and the release calendar's stepper render real `?page=` / `?month=`
  anchors, because a crawler follows `href`s, not click handlers. That is for **link
  discovery** — reaching the cards, products and releases listed past the first page — not
  for indexing the paged URLs themselves: a listing's canonical deliberately omits `?page=` /
  `?month=` (`seo.ts`: paginated variants collapse onto one canonical), so every paged
  variant points at the unpaged page.
- **Split deploys fetch the shell; they don't bake it in.** With `WEB_SHELL_URL` the API
  reads `index.html` from the web container (cached 5 s, revalidated with a conditional
  GET by one request while the rest are served the cached copy — a slow web container delays
  that one request, never the burst behind it) instead of shipping the bundle in the API image, so the two images keep versioning
  independently. The marker makes the edge tolerant of version skew: an older API, one
  without `WEB_SHELL_URL`, the startup gate's `503`, or an API that is down all fall back to
  Caddy's own `index.html` with a `200` — a customised Caddyfile that never forwards
  documents simply keeps the old behaviour.
- **Sitemap `<lastmod>`: honest or absent.** A release date as a card's `<lastmod>` told
  crawlers a page whose price changes daily hadn't changed in years. `cards`/`products.
  updated_at` became an honest change stamp once both catalog upserts skipped byte-identical
  rows (`db::upsert_changed_guard`, `updated_at` out of the compare), so it is the card and
  product `<lastmod>` now. One known gap, left for a follow-up rather than fixed in the
  sitemap: a nonfoil base with a foil-★ sibling is re-stamped every re-import (Scryfall's
  `NULL` foil price against our copied one reads as a change, and the foil-★ copy writes it
  back), so those URLs read "today" — over-reporting freshness on a small set, never hiding a
  change. Sets and precons keep their release date because nothing honest
  is cheaper: `card_sets.updated_at` is a sync touch (every row says today), `precon_decks`
  is rebuilt wholesale, and a per-set `MAX(cards.updated_at)` would be an unindexed pass
  over the whole `cards` heap. Indexing `updated_at` to make that cheap was rejected: an
  index on a column every price write changes makes those writes non-HOT and bloats the
  index (the same reason it stays out of `idx_cards_listing`'s `INCLUDE`); the card chunk
  reads it for free from the heap tuple its primary-key range scan already fetches. A future
  date is never emitted (it is invalid); an upcoming set or precon simply has none.

## Postgres dual-backend

- **Optional Postgres (dual-backend).** `DATABASE_URL`'s scheme picks SQLite (default)
  or Postgres at runtime — both drivers compile in, no cargo feature. SQLite behaviour is
  unchanged. The whole non-search backend is SeaORM query-builder (portable); the search
  compiler, `auth::email_token::issue_with_cooldown` (raw SQL — placeholder renumbering
  plus a PG `pg_advisory_xact_lock` to reproduce SQLite's single-writer atomicity), and
  two migrations (m001's case-insensitive email index, m017's nullable `password_hash`)
  were made backend-aware via a `db::Dialect` seam. Postgres pool sizing
  is `DB_*` env vars (SQLite stays sea-orm's forced single connection). The default test
  suite + CI stay on in-memory SQLite; Postgres/Redis correctness is covered by opt-in
  `#[ignore]` integration tests (`src/integration_pg.rs` + the Redis tests in
  `ratelimit/backend.rs`, gated on `TCGLENSE_TEST_POSTGRES_URL` / `TCGLENSE_TEST_REDIS_URL`) run
  locally against docker (`deploy/docker-compose.yml`) and in the `postgres-redis-tests`
  CI job. Three deliberate cross-backend divergences, all a consequence of keeping SQLite
  byte-identical rather than forcing a shared behaviour: (1) text **sort order**
  (`order:name`/`set`/`artist`, the sealed-**products** name sort, and the `card-names`
  alphabetical tiebreak) follows each backend's default collation — SQLite `BINARY` (byte order) vs Postgres's DB locale — a
  cosmetic display-order difference only, no pagination impact; (2) the `/regex/` filter
  runs the Rust-regex `REGEXP` UDF on SQLite vs POSIX ARE `~*` on Postgres, which parse
  exotic constructs (`\d`, `\b`, lookaround, lazy quantifiers) differently (and, on the
  trgm-indexed columns, Postgres matches the lower-cased text — see "No search leaf or fold plans
  as a per-row subplan" below), so a given regex can match different rows per backend (a Rust-valid pattern POSIX rejects is a 422,
  same as any bad pattern — via the SQLSTATE `2201B` mapping in `error.rs`); and (3)
  case-insensitive matching folds the column with the backend's `LOWER()` while the
  pattern is only ASCII-lowercased, so Postgres's locale-aware fold matches non-ASCII case
  (é↔É) that SQLite's ASCII-only fold does not — except the exact-artist `a=` leaf
  (`compile/artist.rs` `credit_needle`), which folds its needle the way each backend's
  `LOWER()` folds the credit (ASCII on SQLite, full Unicode on Postgres), so on Postgres it
  matches non-ASCII case too. (2) and (3) are narrow result-set
  differences confined to exotic-regex and non-ASCII inputs; ordinary ASCII searches are
  identical across backends.
- **A search leaf that scans `cards` gets a Postgres-only expression index built from the
  leaf's own seam, and a surface that never shows a total doesn't pay for one (2026-09 slow-log
  follow-up).** The keyword glossary's example panel asked the card listing for
  `kw:"<Keyword>"`, eight rows, priciest first — and the listing answers a `Page`, whose `total`
  is a `COUNT(*)` over the filter. That leaf compiles to
  `(',' || LOWER(COALESCE(keywords, '')) || ',') LIKE '%,x,%'`, which nothing indexed, so every
  one of the 365 glossary pages (all in the sitemap) sequentially scanned the whole ~140 MB
  `cards` heap **twice** — the count, then the page — for 5.0 s + 5.2 s per page on prod, at any
  selectivity (a keyword no card carries scans as much as one every card carries). Two changes,
  each measured on a 106k-row Postgres 16 repro of the real schema:
  - **`m…078`, a `pg_trgm` GIN index on the leaf's exact expression** — `m…027`'s mechanism, but
    the expression is rendered from one function (`scryfall::search::array_member_expr`) that the
    leaf compiles through and the migration builds from, with a drift canary
    (`keyword_filter_renders_the_indexed_expression`), because an expression index is matched
    textually and a silent drift would put the scans back (the `m…034` / `HAS_SUBTYPE_SQL_ARMS`
    pattern; issue #413 is what happens with a doc comment alone). Sharing the function only
    guarantees agreement for an index built *after* a change — a deployed Postgres keeps the one
    it built from the old text — so **a change to the expression needs a new migration that
    drops and recreates the index**, and the canary pins the literal for that reason. The cost now
    scales with the matches (a bitmap heap scan touches ~one heap page per matching printing)
    where the scan read ~36,700 buffers whatever the keyword: a keyword under half a percent of
    the catalog — about 340 of the 365 — reads 44–507 buffers, the twenty-odd common ones a few
    thousand (seconds → milliseconds for the tail, a clear win for the rest); for Flying (~9 % of
    printings, spread over a third of the heap) it is a wash, and cold at the default
    `effective_io_concurrency = 1` any broad keyword's bitmap plan pays random reads where the
    scan streamed (~3× between 1 and 0/64). A needle with no word characters (`kw:%`) falls to a
    full GIN scan plus recheck, ~1.5–2× a seq scan — `m…027` has shipped the same hazard for
    `name:%` since day one.
  - **`GET /cards/preview`, the listing's first rows without its `total`** — the same
    `all_cards_query` (so the preview is provably the grid's own first page, like the `.txt`
    export), answered as a `SearchGroup` with one row of over-fetch for `has_more`, the universal
    search's contract. This is what removes the count for Flying too. The number it used to show
    lived in one button label ("Browse all N cards with Flying"), which now reads without it.
    `Page<T>` is untouched (its `total` is non-optional in the generated TS and in the external
    `tcglense-cli`), and a `count=false` flag was rejected: `Page::new` derives `has_more` from
    `total`, so a count-free page would need the over-fetch anyway and would ship a wrong
    `has_more` if it forgot.
  Measured and **not** shipped: a b-tree on the price sort expression (100–1000× for common
  keywords and the bare `?sort=price` listing, but sqlx's prepared statement locks a generic plan
  that walks the price index for *every* keyword, and for a rare or zero-match one that is a
  random heap walk of most of the table — measured worse than the seq scan, the `m…068` shape on a
  public endpoint — plus it makes price-only updates non-HOT across every `cards` index); a
  normalized `card_keywords` mapping table (no gain over the trgm index for the count, and nothing
  for the page half, which must still materialise every match for the top-N sort); and any
  `VACUUM`/`fillfactor` treatment of `cards` *as a search lever* (bloat measured at ~1.3–1.8×,
  default autovacuum is not disabled, not the lever — `cards` has since gained a once-per-tick
  `maintain_cards` pass for index-only-scan visibility, §"Release calendar cold reads", which
  does not change this finding). The sibling `array_member` leaves (`finishes`, `promo_types`,
  `frame_effects`) scan identically and are deliberately unindexed — no surface issues one alone.
- **Card listings count without the sort and fetch ids before rows; one projection index makes
  both index-only (`handlers/shared/card_page.rs`, `m…089`).** Prod (I/O-bound) took 2.9 s for
  the unfiltered page 1, 8–10 s deep, 17–19 s for a deep `t:creature`. Two SeaORM-paginator
  shapes were the cause: `num_items()` counts `(SELECT <70 columns> … ORDER BY …)`, which
  Postgres cannot pull up, so the unfiltered count walked the name index with a heap visit per
  row (111k buffers, against a 23.7k-page heap); and `fetch_page` sorts ≈1.6 KB rows, which the
  planner avoids by walking the name index + heap even for a deep page. The seam counts the
  query cut to `cards.id` with its ORDER BY cleared (still a subquery count — SQLite's `unique:`
  fold is an outer `GROUP BY`), pages the id-only query, then reads the page's rows by primary
  key and restores the order in Rust; the count and the id query run concurrently so two scans
  of the same table share one pass of I/O on Postgres. `idx_cards_listing` — the default order
  as key, partial on `folded_onto_id IS NULL`, the filter/sort columns the daily sync doesn't rewrite
  wholesale as `INCLUDE` —
  turns every non-price pass into a ~4.3k-buffer index-only scan. Measured on the real catalog
  over 1,203 replayed requests (identical totals and bodies): outside the `prints`/`sets`
  leaves 38.7M → 22.9M buffers, 213 s → 84 s to first byte; unfiltered 23.7k → 4.5k (page 1)
  and 110k → 7.9k (deep); a static sort 47.4k → 8.9k; a price sort 47.4k → 28.3k. Trade-offs
  taken: a selective filter's page pays a ~180-buffer primary-key lookup (rows the id query has
  just cached); the `INCLUDE` list is capped by Postgres' 32 columns per index, key included,
  so the rarer leaves (`loyalty`, `defense`, `color_indicator`, `stamp:`'s `security_stamp`,
  most `is:` booleans) still read the heap — `security_stamp` was traded out for
  `illustration_id`, which the `art:` leaf and the `unique:art` fold read (`art:animal`'s count
  23.8k → 5.0k, `unique:art`'s passes 71k–112k → ~4.9k each, index 27 → 32 MB); prices and
  `updated_at` are kept out on purpose (the daily rewrite stays HOT-eligible, the index stable)
  — a price leaf or sort reads the heap once per pass; `edhrec_rank` is in although it is not
  static (provider data `flush_cards` upserts each tick; Scryfall re-ranks as EDHREC's data
  moves): `order:edhrec` is the MCP search default and a listing sort, and the price is that a
  row whose rank changed takes a non-HOT update (a new entry in every `cards` index, this
  32-column one included) — unchanged-rank rows stay HOT-eligible; `sort=set` deep pages still walk the set index + heap (131k →
  50k), since no key order serves both it and the name order. The id list is a plain bound
  `IN (…)`: one prepared statement per page length (the page size in practice), not worth a
  backend-specific `= ANY($1)` array. **The win is a planner choice, so it is only as good as
  the index is compact:** a whole-index pass is costed at `random_page_cost` per page (4 by
  default) against 1 per heap page, and the index is ~17% of the heap, so it wins while the
  index bloats no more than ~1.45× relative to the heap. Observed while benchmarking: after a
  rolled-back full-table `UPDATE` left `idx_cards_listing` at twice its size (the vacuum
  truncated the heap back, not the index), every count went back to the heap seq scan
  (`r:common` 6.6k → 47.6k buffers) until a `REINDEX`. The daily sync does not do that
  (price-only updates are HOT-eligible and the index holds no price), but a one-off rewrite of
  `cards` can; the fix is `REINDEX INDEX CONCURRENTLY idx_cards_listing`, and on SSD-backed
  Postgres the standard `random_page_cost = 1.1` widens the margin (not measured here).
- **No search leaf or fold plans as a per-row subplan, and each rewrite paid something for it
  (`compile::sets::sibling_count`, `foil_variants::has_folded_foil_variant`,
  `catalog::fold_unique_by` / `fold_by_name_ranked`, `compile::text::regex_expr`, `m…090`).** Every
  rewrite was checked row-for-row (plain, negated, composed) against the real catalog on Postgres
  (`art:`'s correlated `EXISTS` stays: Postgres plans it as a semi-join or hashed SubPlan)
  and is pinned against a verbatim copy of the old shape in `rewrite_equivalence_tests.rs`.
  Measured on the real catalog (buffers, warm), before `m…089`:
  - **`prints`/`sets`**: the per-row correlated count (5.0M buffers / 4.3 s for a bare
    `prints>=20`; 75–95 s on prod) → one grouped pass of an oracle-id index then a hash probe
    (`prints>=20` 25k count / 2.9k page 1). Cost: the pass is decorrelated, so it is paid even
    when another filter is very selective — `set:cmr prints>=20` is still ~8× cheaper than before,
    but a tiny result now has a ~2k-buffer floor instead of tens. `m…090` adds `set_code` to the
    key because without it `sets`' `COUNT(DISTINCT set_code)` heap-fetched every row
    (`t:creature -sets>5` page 1 649 → 112k); `m…009`'s narrower index stays (the planner keeps
    choosing it for `prints` and the per-card printings reads, unmeasured against the wider key).
    The fixed counts (an orphaned holding 0, a NULL-oracle card 1) are `CASE` branches with
    literal results: the first cut OR'd them in, and Postgres pushed that `cards`-only
    disjunction below the holdings listings' `collection_items LEFT JOIN cards`, so a ~200-card
    collection's `prints=1` / `sets=1` went from 200 pkey probes to a Seq Scan of `cards`
    (1.4k → 24k buffers, ~16 → ~80 ms warm, count and page); the `CASE` keeps the nested loop
    and the catalog grid's `prints=1` pages are unchanged. It is rendered **only when a branch
    is needed**: wrapping `prints>=20` / `sets>5` too made most catalog pages ~40% cheaper but
    tipped their `sort=set` deep pages into walking the set index + heap (4.4k → 97k / 4.8k →
    68.5k buffers), so those keep the bare guarded `IN`. (`prints=1` / `sets=1` sorted by set
    walk that index at depth in either form — 58k / 41k — the known `sort=set` weakness.) **Holdings listings pay a floor for the decorrelation:** the grouped `IN` is
    a whole-game aggregate whatever the collection's size — a 5-card collection 90 → ~670
    buffers (`prints`) / ~1.5k (`sets`), a 200-card one 14.6k → 1.4k–2.3k, a 20k-card one
    930k → 24k (the count; the old form was a per-row subplan over a hash join there).
  - **Regex on Postgres**: rendering `LOWER(COALESCE(col, ''))` lets `pg_trgm` answer
    `o:/whenever .* dies/` from the GIN index (23.9k → 2.1k buffers; `name:/^lightning/` 23.7k →
    400). Costs: a pattern with no extractable trigram (`o:/x/`, `o:/^$/`, `o:/\d+/`) keeps the
    same seq scan and pays ~30–80 ms more CPU for the per-row `LOWER`; and lowering the subject
    differs from `~*` alone for `İ`, titlecase digraphs and final sigma — absent from every
    indexed column today, so theoretical (only the three trgm-indexed columns are lowered; `ft:`
    `a:` `wm:` keep the bare subject).
  - **`unique:` fold (Postgres)**: `id IN (SELECT MIN(id) … GROUP BY COALESCE(key, '#'||id))`
    planned, always, as a nested loop of primary-key probes (Postgres estimates 200 rows for any
    aggregate's output) — 139k (`unique:cards`) / 183k (`unique:art`). `(id IN (SELECT MIN(id) …
    key IS NOT NULL GROUP BY key) OR key IS NULL)` is a hashed SubPlan: two passes of the filter,
    47k pre-`m…089`, ~8.7k over `idx_cards_listing` for `unique:cards`. **Not a free win:** the
    old shape cost one pass plus ~3 buffers per surviving group, so a *selective, unindexed*
    filter (few groups) now costs up to ~2× (`unique:cards r:special` 24.8k → 47.3k pre-index),
    and a selective filter's first page can flip to a name-index walk (the OR'd subplan is costed
    at ~50%). Taken because the new worst case is bounded at two filter passes, while the old one
    scaled with the result (3–20× worse for any bare or broad `unique:`).
  - **Foil-★ arm**: the correlated `EXISTS` was already at the seq-scan buffer floor but planned
    serially; `cards.id IN (…)` parallelises (`is:foil` count 0.6 s → 80 ms, `is:rainbowfoil`
    1.2 s → 73 ms). One pre-`m…089` regression: `set:sld is:rainbowfoil` page 1 flipped to a
    name-index walk (3.1k → 31.7k) on the same ~50% OR-subplan estimate; over the listing index
    both shapes pick the same 1.1k-buffer plan. The extra `cards.id IS NOT NULL` is for the
    holdings LEFT JOIN (an orphan's `NULL IN (…)` would be NULL, and `not:foil` would drop it).
  - **Universal search card leg (Postgres)**: the fold grouped every matching name and probed the
    primary key once per group to keep six (`a` 111k, `ar` 45k); with the ranking and `LIMIT`
    pushed into the grouped subquery it is one filter pass (~23.7k pre-index, ~4.3k over it) and
    never worse in any term measured. The cost is statement size: the rank expressions render
    twice, so the worst-case term's bind count grows (still far under 65,535; pinned).

## Transactional email (Resend / Cloudflare)

- **Providers are interchangeable, pick one:** the `Emailer` enum sends through either
  [Resend](https://resend.com) (`RESEND_API_KEY`) or [Cloudflare Email Service](https://developers.cloudflare.com/email-service/)
  (`CLOUDFLARE_EMAIL_API_TOKEN` + `CLOUDFLARE_ACCOUNT_ID`, a both-or-neither pair). Both
  are single-POST HTTPS JSON APIs on the shared client, both share `EMAIL_FROM`, and both
  paths render the identical messages — the only asymmetries are the URL/auth/`to` shape
  (Resend takes `to` as an array, Cloudflare as a string in `/accounts/{id}/email/sending/send`)
  and that Cloudflare's `client/v4` envelope is checked for `success:true` on top of the HTTP
  status. **Resend takes precedence when both are configured** (an existing Resend deploy is
  unaffected by the mere presence of Cloudflare variables); the choice is logged at boot. This
  is an enum, not a trait object — two providers don't yet clear the rule-of-three bar for a
  `Provider` trait, and the enum matches Turnstile/`collection_import`.
- **Transactional email:** sends ride the shared reqwest client with a
  10s per-request timeout; there is no retry/queue — every account-lookup endpoint
  (register / resend / forgot) **spawns** its send off the request path and swallows
  failures (a surfaced 502 would only fire for existing accounts), and a dropped
  registration-completion mail is recovered by re-POSTing register. **Disabled mode
  (no email provider) returns the registration-completion token in the register
  response instead of emailing it** (the SPA drives straight to the set-password step;
  login skips the unverified-`403` gate — see the auth contract) — the intended dev/CI
  posture, gated by `ALLOW_INSECURE_DEV_AUTH=true`; internet-facing registration
  refuses to start in that mode. The disabled emailer normally **logs the whole message
  body** so the otherwise-unrecoverable dev link can be read from stdout — but that body
  carries a live single-use reset/verification token, so `Emailer::from_config`
  **withholds the body on an internet-facing host** (`Config::looks_like_production()`):
  a public deploy that runs with signups closed but no email provider (existing users
  can still request a reset) then never writes a live token into aggregated logs. Configure
  an email provider so account mail is actually delivered. **Residual timing channel:**
  the send runs off the request path, but token *issuance* is an on-path DB write that
  happens only when the account exists, so register/forgot/resend carry a
  sub-millisecond exists-vs-not timing difference. It's left unmitigated (login is the
  one path given explicit dummy-hash equalization) because every probe costs a fresh
  Turnstile solve plus the per-IP budget, making statistical sampling of a few-ms delta
  impractical; the observable response semantics (identical status + empty body) stay
  generic. `onboarding@resend.dev`
  (the default From) only delivers to the Resend account owner's address; production
  needs a verified domain + `EMAIL_FROM`. The 60s registration/resend/forgot mail
  cooldown stays **DB-backed** (the atomic `issue_with_cooldown` insert — on Postgres a
  `pg_advisory_xact_lock` keeps it exactly-once under a pooled writer), not Redis, so it
  holds across instances regardless of the rate-limiter backend.

## Collection import

- **Collection import (Archidekt / Moxfield):** the full mechanics (async `202` + job
  polling, the single-slot queue, per-provider 20/min rate limiters + `429` back-off,
  provider dispatch, the reconcile engine) are contract-documented in
  `docs/api-contracts.md`. The trade-offs: both providers' APIs are unofficial and
  undocumented (may break on their side); a private/missing collection is a `404`, an
  empty one a `422`, and a mirror/replace that matches **zero** catalog cards is refused
  (so it can't wipe a collection against a misresolved/unsynced source). Every import is
  **one-off and user-triggered**: nothing about the source is stored, so there is no saved
  link, no re-sync, and no background sync. (Both were removed along with the incremental
  "smart" sync they existed to make cheap — an incremental re-sync that could never remove
  a card deleted upstream was a second, subtly-wrong reconcile path to maintain for a
  saved-link surface almost nobody drove; `m..072` drops `collection_sources`.) Cards not
  in our catalog are skipped (surfaced in
  the summary's `unmatched_*`). The layer is provider-generic: another service is a new
  `Provider` variant + module. The import **job queue + per-provider rate limiters
  remain per-process** even with `REDIS_URL` set (Redis backs only the auth/user rate
  limiters): a multi-instance deploy's job polling can 404 when
  `GET …/import/jobs/{id}` lands on a different instance than ran the job (jobs live in
  `AppState.imports`, lost on restart) — fixing that would need a shared job store + a
  distributed rate limiter (or a dedicated worker). This is intentionally out of
  scope — imports are rare, single-slot, and the client just re-imports.
- **Moxfield link import is temporarily disabled:** because we don't yet have an approved
  User-Agent (below), Moxfield's *live* link import is turned off for now.
  `Provider::network_import_enabled()` is the single source of truth (returns `false` for
  Moxfield); the import handlers reject a Moxfield URL import with a `422` pointing the
  user at the CSV upload, and the web import dialog shows Moxfield in the link picker but
  greys it out. Moxfield's
  **CSV upload** needs no network and is unaffected — it's the supported way to import a
  Moxfield collection meanwhile. Re-enable by flipping that method to `true` (and dropping
  the `disabled` flag on the web picker's Moxfield entry) once the approved UA is in place.
- **Moxfield URL import needs an approved User-Agent:** since late 2024 Moxfield fronts
  `api2.moxfield.com` with bot protection that only serves allow-listed clients; they
  approve a specific User-Agent string on request (email support@moxfield.com — treat the
  granted string as a credential). Set it as `MOXFIELD_USER_AGENT`; without one a URL
  import may be rejected (`403` → a clear "needs an approved User-Agent" 502, pointing
  the user at the CSV upload, which needs no network) — or **tarpitted** (observed live:
  a page dripped over ~7 minutes, defeating per-read timeouts), which is why each page
  fetch carries a whole-request 60s deadline so a tarpitted import fails instead of
  monopolising the single import slot for hours. Moxfield pages 100 rows at a time
  (`/v1/collections/search/{id}`, paged on `totalPages`), so URL imports are much faster
  than Archidekt's 25-row pages. `isProxy` rows are skipped. Binder URLs (`/binders/…`) are a different endpoint and are rejected —
  only collection URLs import for now.
- **Collection CSV upload:** the mechanics and the defence-in-depth bounds (16 MB body
  limit, row cap, UTF-8-only, BOM strip, per-field bounds) are in
  `docs/api-contracts.md`. The trade-offs: the shape sniff is **ordered**. The two phone
  apps go first, each on a column nothing else writes (Mythic Tools' `Amount`, ManaBox's
  `ManaBox ID`), because both exports also carry a Scryfall ID and would otherwise read as
  Archidekt — where a ManaBox file was refused for spelling its finish `Foil` (issue #669).
  Then **Archidekt** (an id column), ahead of Moxfield because Archidekt's quantity column
  also accepts a "Count" spelling — only then does Count + Edition + Collector Number mean
  **Moxfield**, whose rows carry no card id and pre-resolve by `(set_code, collector_number)`
  (exact match on the trimmed number, set code lowercased; validated 1058/1058 against a
  real export). The same zero-match `Replace` guard applies, so an empty/garbage upload can't
  wipe a collection. The 16 MB cap is generous for either export (Moxfield's full export
  is ~100 KB per 1000 rows) but can reject a huge *all-columns* Archidekt export — its
  user is told to export only the three needed columns.
- **Collection CSV export (issue #232):** the mechanics are in `docs/api-contracts.md`.
  The trade-off worth calling out: a holding stores only two counts (regular + foil), so
  the export **cannot** reproduce the per-copy metadata a real Archidekt/Moxfield export
  carries — condition, language, tags, purchase price, alter/proxy flags — and fills those
  columns with the neutral defaults a fresh export uses (`NM`/`Near Mint`, `EN`/`English`,
  blank, `False`) rather than inventing data. The Archidekt-only `Multiverse Id`/`MTGO ID`
  columns carry the catalog's Gatherer and Magic Online ids since issue #686 (the first
  multiverse id of a double-faced card, and on a foil row the foil printing's own MTGO id
  where MTGO lists one) and fall back to `0` — Archidekt's own default for a card it can't
  map — only where the printing has none; a catalog synced before that migration reads as
  all-`0` until its next card sync rewrites the rows. `Types`/`Sub-types`/`Super-types`
  are **derived** by splitting the stored `type_line` on
  the em dash (front face only for double-faced cards) since we don't store them apart.
  None of this affects the round trip: re-importing keys off the `Scryfall ID` column
  (Archidekt) or `Edition` + `Collector Number` (Moxfield), both of which are faithful. We
  emit the full provider header (all 23 / 13 columns) so the file re-imports cleanly into
  the real services, not just our own uploader. Export is offered for the collection only,
  not the wish list (the wish list has no export-shaped provider format to target) — what a
  wish list gets instead is the **shopping list** (`GET /api/wishlist/{game}/buy-list`, issue
  #292), rows a store's bulk-entry page takes rather than a file. Its stores are deliberately
  two: TCGplayer's mass entry, whose `?c=` link format was read off its own page bundle
  (`{qty}-{productId}` per row, `||`-separated, `{qty} Name [SET] number` when there is no
  id), and MTG Mate's decklist search, which offers no URL prefill we could verify (a bot
  wall blocked fetching its form), so that option copies the list to the clipboard and opens
  the page — an honest paste, never a link that silently lands on an empty box. Cardmarket
  (a logged-in "wants" import) and Card Kingdom (a POST-only deck builder) have no link-shaped
  bulk entry either, so they stay on the per-card buttons.
- **The card `adjust` saturates at zero instead of refusing an over-removal.** The
  additive endpoint (`POST …/cards/{id}/adjust`) exists for callers that can't safely
  read-modify-write (a voice/LLM flow saying "remove one"), so "remove one" has to be a safe
  undo whatever the current count: removing 3 of 1 leaves 0 and answers the resulting counts,
  rather than a 422 that would force the very read-first the endpoint replaces. Adding past the
  per-finish maximum still refuses (`422`, nothing written) — a silent clamp there would lose
  copies the caller believes it recorded. Saturation is a SQL `CASE`, not `MAX`/`GREATEST`,
  so one builder statement renders on both backends; a pure removal goes through an `UPDATE`
  so it can never create a row, and both deltas zero is a caller bug (`422`).
- **Sealed products use independent holding tables (issues #364/#435):** collection and
  wish list each track sealed products through matching route families and a shared lower
  engine (`handlers/shared/product_holdings.rs`, `lib/api/product-holdings.ts`, and
  `composables/productHoldingQueries.ts`). The tables remain independent —
  `collection_product_items` and `wishlist_product_items` — instead of putting a nullable
  `product_id` on either card-holdings table: a NULL product id would poison the NOT-NULL
  `(user, game, product)` upsert key, and NULLs in unique indexes behave differently across
  SQLite/Postgres. The shared wire shape is `{ quantity, foil_quantity }`, but the UI exposes
  a single **Quantity** and preserves the foil count on edits: a foil sealed variant is a
  separate TCGplayer SKU, not a finish of the same holding. Product lists are deliberately
  **fixed-sort (recency) and unfiltered** (no `q`/`sort`/facets) because personal sealed lists
  are expected to stay small. Collection import/export and public-sharing remain
  card-only, so adding sealed products does not silently change provider round trips. The
  collection value-history chart does include sealed holdings as a separate line, and the
  movers panel switches between independent Singles and Sealed rankings; both reuse the same
  current-count and captured-price assumptions as the original card analytics. Value history
  deliberately ignores holding add dates, revaluing the whole current basket at every historic
  price point; movers rank the currently owned items — by the **single-copy** price change of
  the owned finish that moved most, never scaled by how many copies are held (a $10 card up
  $1 owned twice used to read "$20 +$2", i.e. as the card's price doubling) — rather than
  reconstructing ownership.
  Their 1d lists independently fall back one available snapshot when the newest comparison has
  no non-zero movers, while longer windows stay anchored to the newest snapshot; `day_as_of`
  reports the fallback date only when that retry actually found movement. The retry's baseline
  normally costs **no extra query**: the anchor query already selects each item's snapshot at
  or before `latest - 2`, which *is* that baseline whenever captures are daily. The extra
  column is worth it because the trigger is a property of the feed, not the user — a flat
  capture day empties every collection's 1d window at once, so a second scan there would double
  the dominant I/O of an uncached, per-user route for every request, all day, against the weak
  prod Postgres. Only a genuine capture gap (nothing captured yesterday) lands on a baseline no
  anchor selected and re-reads the price index. The fallback is deliberately single-step — a
  feed that stalls for several captures shows an empty 1d rather than walking back through the
  history.
  The `% change` lists (`pct_gainers`/`pct_losers`, `?min_price=`) borrow the market trends'
  floor rule rather than inventing one: the floor is judged on the window **baseline** (all
  time: each finish's own earliest price), so a penny card can't top the list on a 400% blip.
  Every `%` mover is also a `$` mover, so the 1d fallback's trigger stays `$`-only and the
  lists add no price-history reads — only a ranking pass and a few more catalog rows — though
  a holding's `%` finish can differ from its `$` one. The MCP `get_holdings_analysis`
  projection deliberately stays `$`-only: the extra lists would cost prompt bytes and
  tool-list budget for little an assistant can't derive.
- **The value change (`…/value-change?window=`) is a third read, not a client-side
  subtraction of two chart points or a sum over the movers.** The landing shows the delta beside
  its totals on every visit, while the chart and the movers rest collapsed and fetch nothing —
  so it must not cost a windowed value-history fetch (`O(cards × days)`), and the movers are
  top-5 single-copy lists, not totals. It is the cheapest shape the anchors allow: two
  `SnapshotSeek` point-seeks per held item (newest, and at-or-before the window's target day;
  all-time swaps the second for the two `first_priced` walks the movers already pay), summed
  quantity-weighted in Rust. The windows are the movers' seven, one shared choice scoping all
  three lines (they are one request, cached per window) — picked from any line's own window
  tag, which opens a menu, rather than a standing control that would crowd the header — and
  persisted per device, opening on a **week** for the same reason the movers panel does — daily moves are often tiny or empty on a
  young collection. Three deliberate choices: (1) each kind is anchored to **its own**
  newest snapshot, as the movers are — one shared axis would read a sealed feed that lags the
  cards by a day as a permanent `0.00`; the `total` sums the two and reports the later date;
  (2) a finish counts toward the movement only when priced at **both** anchors, so a printing
  whose history began inside the window is counted in the value but not as a gain (the chart,
  which shows every priced day, is where that step belongs), and `previous_usd` is defined as
  `value − change` so the three figures can never disagree; (3) there is **no** flat-capture
  fallback — an unchanged capture is an honest `0.00`, not yesterday's movement relabelled: the
  movers fall back because an *empty list* reads as "no data", whereas a zero delta is the
  answer. The figures ride the snapshot day while the totals beside them are the live summary,
  so on a day the capture lags the live prices the two can differ by that lag; the line's
  tooltip names the capture it is measured to.
- **Foil-variant consolidation (issue #209):** some sets (Secret Lair especially) print
  the **foil** of a card as a *separate* Scryfall object whose collector number is the
  nonfoil's plus a star — `sld` `741` (nonfoil) and `741★` (foil). Left alone, importing
  the `741★` printing lands as its own owned card *beside* the `741` you already track —
  two rows for one card. Our model tracks regular **and** foil per card, so
  `collection_import::consolidate` folds a foil-★ holding onto its base as a **foil copy**.
  Two folds run before every reconcile (network import, CSV upload, and pasted text): the
  **incoming** import is remapped onto the base (`apply_foil_remap`), and any star row the user
  **already holds** — a legacy pre-#209 import, or a manual add of the `…★` catalog card
  (which is still a distinct, addable card) — is folded onto its base and deleted first
  (`fold_existing_star_holdings`), so a star holding never coexists with the base and
  double-counts. The rule is deliberately **conservative**: only a `finishes="foil"` star
  with a `finishes="nonfoil"` sibling (same set, oracle id, and collector number sans the
  star) is folded — the case where the base genuinely can't be foil on its own. An
  **ambiguous** star (base itself `nonfoil,foil`, ~8 old Invasion-block/STX cases), an
  **etched** star, or a star with **no base** (a standalone promo) keeps its own holding —
  those are genuinely distinct printings. **Pricing:** Scryfall keeps the foil price only on
  the `…★` object, so `scryfall::enrich_foil_variant_prices` copies it onto the nonfoil base
  each sync tick (before the price snapshot, so it's captured into history too); without
  this a folded foil would value at $0 against the base's empty foil price (~94% of pairs).
  The base card then carries **both** prices, so the public catalog shows a foil price on it
  as well. When the periodic sync is off (`SYNC_ON_STARTUP=false`), `tasks::start` still runs
  the enrichment once at boot, so a holding folded by the migration doesn't sit at $0. **Perf
  (weak, cold prod Postgres):** the enrichment is **star-driven** — an `UPDATE…FROM` that starts
  from the ~1,851 `…★` stars via the partial index `m…044_add_cards_foil_variant_star_index` and
  strips the trailing star (`substr(…, 1, length(…) - 1)`) to point-seek each base — replacing an
  earlier base-driven correlated form that full-scanned the wide `cards` heap twice (once for the
  ~40k nonfoil bases, once to hash the ~12k foil rows) to find ~1,627 pairs, ~8 s on the cold prod
  box. It scans only the tiny star set and point-seeks each base, so it is **robust to
  visibility-map state** (unlike a covering index — see the snapshot-read note under §Price
  history): ~3.9× fewer buffers whether or not the preceding sync just churned the heap. One
  consequence of folding to a single dual-finish card: an **Overwrite** import that lists the
  base's nonfoil but not the foil-★ sets the base's *absolute* counts (foil → 0) — the same
  authoritative behavior Overwrite already applies to any card owned in both finishes (the
  provider models the foil separately, so a full import that omits the `…★` means "no foil");
  Merge adds instead, so a user tracking a foil their import omits should use that mode.
  Legacy duplicate rows that predate the fix are also folded
  once by the `m…023_consolidate_foil_star_holdings` **migration** (the same rule in
  cross-backend SQL, wrapped in a transaction so a crash-interrupted boot re-runs cleanly;
  irreversible, so `down` is a no-op) — belt-and-braces for a user who never re-imports; a
  re-import folds them anyway via `fold_existing_star_holdings`. Only the *holding* is
  consolidated here — the star's own card row is untouched, so a set's owned-card badges show
  the count on the base card, not the star; whether the star keeps a **tile** of its own in a
  grid is the separate display fold below.
- **Foil-variant consolidation, catalog side:** the same fold now also applies to the public
  card **listings**, for the same reason it applies to holdings — once the enrichment above has
  copied the star's foil price onto the base, such a star is a second, near-identical tile for
  one card. "Secret Lair x Hatsune Miku: Sakura Superstar" listed six cards twice, the
  duplicate showing the same foil price as the original, which is what surfaced this.
  **But the pairing rule above is not the right rule for hiding a row.** It matches 1,627 pairs
  catalog-wide and only 110 are Secret Lair: 1,052 are 7ed/8ed/9ed/dkm cards whose foil is
  *black-bordered* where the nonfoil is white, 16 more differ by watermark, artwork or flavour
  text, and 3 of the Secret Lair pairs differ by border and full-art. Those are printings a
  visitor can tell apart, and ones the app's own `border:`, `wm:` and `art:` leaves query
  directly — hiding them would have emptied `set:8ed border:black` and made 8th-Edition foils
  unreachable from any SPA path. A wrong pair costs nothing when you are copying a price and
  costs a printing when you are hiding a row, so the display fold adds
  `foil_variants::same_printed_card` on top: border colour, watermark, frame, frame effects,
  full-art, illustration, security stamp **and flavour text** all equal, and `promo_types` equal
  except for foil-**treatment** tokens the star adds. Flavour text earns its place there because
  it is printed on the card *and* searchable: a 10th-Edition premium foil prints flavour text
  where its nonfoil base prints reminder text, and 17 of the 40k pairs re-set the line
  ("Defence"/"Defense"), so folding those would hide the only row `ft:` / `has:flavor` can
  match — the same loss `border:` would take on a 9ed pair. That leaves ~500 pairs folded —
  10e (88 attribute-identical), 40k/t40k (`surgefoil`) and the Secret Lairs
  (`rainbowfoil`/`galaxyfoil`) — and 1,127 sparing their own tile. Five consequences worth
  knowing:
  - **It is decided once, not per query.** `refresh_foil_variant_folds` runs beside the price
    enrichment each sync tick (and once at boot on the no-sync path) and records the answer on
    `cards.folded_onto_id` (`m…076`); `handlers::catalog::catalog_cards` — the one base query
    every grid builds from — filters `IS NULL`. The first cut derived the rule per row with a
    correlated `EXISTS`; Postgres De Morgans that out of the `NOT (…)` and converts it to a
    *hashed* SubPlan whose build sequentially scans the wide `cards` heap, once per statement,
    on the page **and** its `COUNT(*)` — which `list_cards` pays twice per page. Measured on
    Postgres 16 over a 108k-row catalog shaped like the real one: a listing page went
    48.2 ms / 7 050 buffers → **0.14 ms / 70**, and the pagination count 1 454 ms / 8 220 →
    **36.7 ms / 3 249**. An attribute comparison is also simply unwritable as portable SQL, so
    the pass is plain Rust over a bounded set. The `is:foil` arm is an uncorrelated
    `cards.id IS NOT NULL AND cards.id IN (SELECT fv.folded_onto_id … WHERE fv.folded_onto_id
    IS NOT NULL)` probe (a correlated `EXISTS` until it planned as a serial per-row subplan),
    whose subplan is an index-only scan of `m…076`'s partial index — its ~500 non-NULL entries
    and nothing else (built once) — not a heap scan; the `cards.id IS NOT NULL` guard keeps an
    orphaned holdings row (the LEFT JOIN's all-NULL `cards`) under `not:foil`.
  - **It is a presentation fold, never a delete.** The star row stays in `cards`, so its
    Scryfall id keeps resolving everywhere a card is looked up **by id** — the detail page and
    its prices/rulings/art-tags/oracle-tags/sealed reads, existing collection/wishlist/deck/alert rows, and
    provider imports that name the `…★` printing. Sealed-product contents, the name
    autocomplete, the scanner's fingerprint index and the sitemap are exempt for the same
    reason (each wants the star specifically, or names it in its own right).
  - **`finishes` on the base is deliberately not widened** to `nonfoil,foil`: `nonfoil`-exactly
    is the load-bearing half of the pairing rule in all of its homes, so widening it would stop
    the enrichment and the holdings fold for the very cards it fixed. `is:foil` instead ORs in
    `has_folded_foil_variant`, an indexed semi-join on `folded_onto_id`. The **foil-treatment**
    leaves (`is:rainbowfoil`, `is:surgefoil`, …) get the same arm one level down, reaching the
    folded star's own `promo_types` — those tokens live only on the star, so without it the
    fold would have emptied `set:sld is:rainbowfoil` exactly as it would have emptied
    `set:sld is:foil`.
  - **The two counts that name the grid follow it.** A drop's `card_count` is computed over
    folded rows, and a set's `card_count` — Scryfall's own set-object number, stored
    verbatim — has the folded rows subtracted, so neither header overstates what a visitor can
    page through. All three reads that publish it adjust through the one `FoldedSetCounts` seam
    — the set list, a single set's own read, and the collection/wish-list (and public-mirror)
    tiles via `build_collection_sets`, where `SetTile.vue` also uses it as the
    collection-completion denominator — and the subtraction is **floored at zero**, since
    `card_sets.card_count` and `cards` are written by different passes and a partial sync must
    publish a stale number rather than "-1 cards".
  - **A drop that names only the star still claims its base.** 117 of the seeded snapshot's 120
    `…★` numbers list both, and the other three are genuine orphans with no base card at all —
    but the snapshot is a runtime overlay, so `DropTable::drop_for` re-tries a miss with a
    trailing star rather than letting a folded card fall into "Other".

  One more coupling lives in the ingest upsert: `folded_onto_id` is *ours*, not the provider's,
  and `flush_cards` builds both its `update_columns` list and its `upsert_changed_guard` from
  `Column::iter()` minus a deny-list — so it is denied in **both**, or every sync would wipe
  the folds and, because the guard would see each folded row as changed, mass-bump `updated_at`
  and drag them into every narrowed price-alert scan.

## Decks (issue #363)

- **A new *container* surface, not a third holdings twin.** The collection and wish list are
  twin singletons (one implicit list per `(user, game)`) that share one engine
  (`handlers/shared/holdings.rs`, `makeHoldingApi`, `makeHoldingQueries`). A deck is a
  *first-class, one-of-many* container, so it can't ride that engine (there is nowhere for a
  `deck_id` axis in a flat `/api/{base}/{game}/…` URL or a `[prefix, game]` query key). Decks
  therefore live **beside** the flat card-holdings factory — with
  their own tables (`decks` / `deck_sections` / `deck_cards` / `deck_folders`), their own
  `handlers::decks` module, and their own web api/composable modules keyed under
  `deck`/`decks`. But a deck *card* is shape-identical to a holding, so `deck_card::Model`
  implements `HoldingCounts` and the deck reads reuse `summarize_holdings` and the `Card` DTO
  for free (the deck detail sorts its cards by name directly rather than through
  `apply_card_sort`); the only duplicated backend query is the one `deck_id`-scoped base select. This is the CLAUDE.md anti-fork rule applied correctly — reuse the *lower*
  seams, don't force the singleton engine.
- **Sections are Archidekt-style categories, not fixed boards.** A `deck_sections` table
  (per-deck, `position`-ordered, unique name) with `deck_cards.section_id` gives custom,
  renamable, reorderable buckets a card can be moved between — the model the issue asked for,
  and a superset of a fixed mainboard/sideboard. A new deck is **seeded** with a curated
  default set (`DEFAULT_SECTIONS`: the common type buckets, then functional categories — Ramp,
  Removal, Tutor, … — then Maybeboard) so it has a ready structure; empty sections are hidden
  in the UI behind a toggle. The unique key is `(deck_id, card_id, section_id)`, so a card may
  sit in several sections; deleting a section **reassigns** its cards to the deck's first
  remaining section (never orphaning them), and the deck's *last* section can't be deleted
  (a deck must always have somewhere to file a card).
- **Automatic filing is deliberately type-only.** A normal add targets "Automatic" by default
  and uses the card's front-face type to choose Lands / Creatures / Planeswalkers / Instants /
  Sorceries / Enchantments / Artifacts (in that priority order); an explicit section selection
  always wins. A missing/unknown preset uses an explicit Mainboard or Other catch-all when one
  exists; otherwise the add UI requires a section choice instead of silently filing into the
  first section (often Commander or Sideboard). Imports apply the same rule only to generic
  Mainboard rows and expose an
  `auto_categorize` switch (default true); provider categories such as Commander, Ramp, or
  Sideboard remain authoritative. Functional buckets cannot be inferred safely from oracle text
  (a treasure maker may or may not be "Ramp"), so they stay manual.
- **Per-deck sharing is a boolean column, not a visibility table.** Collections needed the
  separate `collection_visibility` table because a bag of holdings has no owning row to hang a
  flag on. A deck *is* the shareable unit (one row, 1:1), so `is_public` lives on the deck row
  and the public read (`sharing::decks::public_deck`) is a plain `is_public`-filtered load
  (no helper). Everything else mirrors #361 verbatim —
  `resolve_public_user`, the username-first `409`, the single `404` for every miss (no
  existence oracle), and the CDN-cacheable `public_holdings` group. Deck ids are globally
  unique, so the public URL is game-agnostic (`/api/u/{handle}/decks/{id}`), a static sibling
  of `/api/u/{handle}/{game}` that axum's static-wins routing keeps unambiguous.
- **The ownership check is the one genuinely new invariant.** `deck_cards`/`deck_sections`
  carry no `user_id` (they hang off `deck_id`), so unlike every collection query — which
  filters `user_id` directly — a deck route must first `load_deck` to prove the parent is the
  caller's, returning **404** (not 403) for someone else's deck so a deck id can't be probed.
  A security test pins this.
- **The deck page's top is one collapsible, and its state is remembered.** By issue #684 nine
  analysis panels — each already resting collapsed on two rows — stood between a deck's header
  and its card list (~1,900px on a desktop, most of three screens on a phone). Rather than
  trimming panels or shrinking their resting rows further, `DeckOverview` wraps the whole
  stack behind one disclosure and shows a chip strip in its place, each chip a pure function
  (`lib/deckOverview.ts`) of the very response the corresponding panel renders — so a reader
  who never expands still gets every verdict, and the strip can't disagree with the stack.
  Two choices were deliberate. The strip's reads are the panels' own, under the same query
  keys, so a collapsed page asks the server exactly what the old page did and expanding
  opens the panels onto entries the strip already filled (a stale entry still revalidates on
  the panel's mount, and the comparison panel's deck-list read is its own, as before) — the
  alternative, deferring every read until expanded, would make the chips a second round trip
  after the deck. And the toggle is **persisted** (`stores/deckView`),
  overturning the panels' per-mount precedent on purpose: that precedent guards two sibling
  disclosures from disagreeing across a reload and phone visitors from a remembered
  full-height panel, but this disclosure is the page's layout rather than one deck's question,
  and someone who wants the whole picture shouldn't re-open it on every deck. The rejected
  alternative was folding the strip into the header line: a breach chip in red beside the
  deck's name reads as a title, not a verdict, and the header already carries the actions.
  `DeckRoles` is the one panel with a verdict-shaped answer the strip doesn't carry — its
  resting row *is* the card list's role filter, and a count of roles is not a verdict; since
  that control now unmounts with the stack, the views clear the role filter on the overview's
  `collapse` event rather than leave a narrowed list with nothing on the page naming why. Two
  panels inside the stack have no chip at all because they have nothing to say until asked
  (the test hand, the comparison) — and the comparison is a link (`?compare=`), so the owner
  view opens the overview once at setup when the page is entered on one, or the link would
  land on a page showing no comparison.
- **The web editor is extended, not forked.** The debounced/serialized/dirty-guarded
  absolute-count editor (`useOwnedCountEditor`) gained an optional `saveFn` injection: decks
  pass a writer that PUTs a `(deck, section, card)` row while reusing all the tricky flush
  machinery, and the existing collection/wish-list callers are untouched (they leave it unset
  and keep the internal mutation path). Before a card changes printing or section, the UI
  explicitly flushes that debounce so a trailing absolute-count write cannot recreate the old
  row. All three backend card mutations also serialize through a transaction-held update of the
  parent deck row, preventing a Postgres read/merge/write race. The deck view derives colour identity, card-type,
  nonland mana-curve, average-mana-value, and hypergeometric draw-odds analytics directly from
  its already-bounded `DeckDetail.cards` payload, so stats add no API request. Draw odds start
  with Commander / Companion / Sideboard / Maybeboard / Signature Spells excluded and expose
  section checkboxes so custom deck structures remain explicit. Printing changes
  use one atomic deck endpoint: the replacement must share the current card's `oracle_id`
  (same-name fallback only when both ids are absent), existing target counts merge, and the
  picker pages through the full exact-name result set (including 800+ basic-land printings).
- **Printing discovery is shared; mutations are not (issue #430).** Collection/wish-list
  quick add, deck quick add, and deck replacement all consume `usePrintingPicker` plus
  `PrintingPickerGrid` / `PrintingTile`. The query is one infinite family keyed exactly as
  `['card-printings', game, name]`, accumulating the all-cards endpoint's 200-row pages so
  every printing remains reachable; callers no longer mint incompatible paged/unpaged cache
  entries. Filtering stays client-side over the **loaded pages only** — fetching every page
  before the first render would add several requests for basic lands — and the shared grid
  explicitly says so whenever more pages remain, with Load more still available even on a
  zero-match filter. The tile owns artwork + printing metadata + display-currency price and
  common current/loading/disabled states, while slots/thin wrappers keep absolute holding
  editors, additive deck writes, and atomic replacement out of a domain-mode switch. The
  scanner keeps its compact Select but shares the same query + metadata label; when OCR gives
  a set code it loads all pages before auto-picking, avoiding a partial-list fuzzy match that
  could hide the exact older printing beyond row 200.
- **Format legality rides the shared `Card` DTO; deck breach is client-derived (issue
  #557).** `cards.legalities` (the verbatim Scryfall object, already stored for `f:` search)
  is parsed into an optional `legalities` map on the shared `CardResponse` — so it appears on
  *every* card payload, lists included. The alternative (a rulings-style
  `/cards/{id}/legalities` endpoint) was rejected: the deck page needs legalities for **all**
  of a deck's cards to show breaches, and per-card fetches or a bespoke bulk endpoint cost
  more than the field, which is highly repetitive JSON that gzip collapses to a few KB per
  60-card page while the DB already selects the column. Deck "in breach" is then evaluated
  client-side (`web/src/lib/legality.ts`) from the `DeckDetail.cards` payload the page
  already holds — same pattern as the deck analytics above, and it keeps owner/public views
  in lockstep for free. Semantics are deliberately conservative: `deck.format` stays free
  text on the wire and is normalized (aliases: EDH, PDH, Comp. Brawl, …) to a legality key —
  a custom/unknown format means *no evaluation*, never "everything is illegal"; a card with
  missing/malformed legality data is counted as unknown, never flagged; `banned`/`not_legal`
  always breach; `restricted` breaches only past 1 total copy per name (Vintage's rule) —
  except in Pauper Commander, where Scryfall writes `restricted` to mean "legal only as the
  commander", so it breaches anywhere *but* the command zone. The malformed-JSON tolerance
  lives in one place (`parse_legalities` in `handlers/shared/dto.rs`): a bad row degrades to
  `null`, it never fails the request.
- **Print details ride the detail route only — the mirror of the call above (issue #673).**
  The card page also wants artist, flavour text, finishes, frame/border/stamp/promo types,
  the Reserved List flag, produced mana, a Battle's defense and the EDHREC/Penny ranks —
  ~20 more `cards` columns. Legalities earned their place on the shared `Card` because
  *every* card of a deck needs them at once; these are read one card at a time, on the one
  page that shows a single printing, so putting them on `Card` would inflate every grid
  page, deck payload and holdings page for nothing. Hence `CardDetailResponse` (`CardDetail`
  on the wire), returned by `GET /api/games/{game}/cards/{id}` alone. It **flattens**
  `CardResponse` rather than nesting it, so the addition is backwards-compatible for a
  client typed against `Card` (the alternative — a sibling `/cards/{id}/details` endpoint —
  was rejected: the page already fetches the card, and a second round trip for fields that
  are on the row the first query selected buys nothing). The wrapper is a projection with
  one derived pair: `finishes`/`promo_types` union in a folded foil-★ star's, since the
  fold hides the star from every listing and copies its foil price onto the base while the
  pairing rule forbids widening the base's stored `finishes` — publishing the column verbatim
  put "Regular" only beside a foil price on ~500 pages (caught in review). Otherwise NULL
  booleans read as `false` (they are provider flags every card carries, so NULL only ever
  means a row the sync predates), NULL CSV columns read as `[]`.
- **Deck-construction rules are derived from the card payload, not a curated table
  (`web/src/lib/deckRules.ts`).** The per-card ban list only answers "may this card be in
  the format" — the questions players actually get wrong are deck-wide: 101 cards, two
  commanders that don't pair, an off-colour card in the 99, a fifth Lightning Bolt. Those
  live in a sibling module (`legality.ts` composes the two into one `DeckLegality`, so the
  views still render a single thing), keyed by the same legality key, with a small rule
  profile per format (deck size, copy limit, sideboard cap, command-zone kind). Card-level
  facts are read from data the payload already carries rather than hard-coded lists:
  `cardCopyLimit` parses "A deck can have any number of / up to <n> cards named …" out of
  the oracle text (so Rat Colony, Seven Dwarves and any future member of either cycle work
  with no code change), commander eligibility is the type line plus "can be your commander"
  (plus rule 903.3a's creature-outside-the-battlefield clause, which is what makes Grist a
  commander — read off its own text, not a card list; Pauper Commander instead wants any
  creature, since the *uncommon* half of its rule is already Scryfall's `restricted` marker),
  and pairing is the Partner / Partner with / Friends forever / Doctor's companion / Choose
  a Background abilities. The **zone** is the one thing the wire can't tell us — a
  `deck_card` has no board role — so it's read from the section *name*
  (`Commander`/`Command Zone`/`Sideboard`/…), which is also what the importer writes.
  Conservative by the same rule as above: a format with no profile gets no deck-wide
  checks at all, an empty deck and an empty command zone are never judged, and "you aren't
  finished yet" (under-size, no commander picked) is a **warning** severity that keeps the
  banner amber instead of declaring a half-built deck illegal.
- **Deck import/export is a sibling pipeline, not collection reconcile (issue #389).** The
  provider *deck* endpoints and uploaded deck-list rows carry a category/board that the flat
  collection intermediate cannot represent. `deck_import` therefore produces `DeckCardRow`
  values and writes the new deck, its imported sections, and its aggregated cards in one
  transaction. Explicit provider categories stay exact; when `auto_categorize` is enabled
  (the default), only generic Mainboard rows are filed into the preset type buckets above. It
  deliberately reuses the lower collection seams — foil classification,
  external-id and Moxfield `(set, collector_number)` resolution, provider throttling/back-off,
  and `ImportError` mapping — but never calls collection reconcile/consolidate. Empty and
  zero-match imports create nothing. Archidekt permits multiple categories per card while our
  schema files one row in one section, so its first category is the primary section; this avoids
  multiplying the card count. Moxfield's boards map directly, including signature spells,
  with each nested board independently falling back to the older top-level shape. The inverse
  exports preserve sections and regular/foil buckets in provider-shaped CSV or Moxfield-style
  text.
- **Live deck fetches stay small and policy-gated.** A deck is one provider object, so the route
  runs inline rather than entering the long-lived paginated collection queue, while sharing the
  same global provider limiters. Archidekt live URLs are enabled. Moxfield live URLs remain
  behind `Provider::network_import_enabled()` and the approved `MOXFIELD_USER_AGENT`, exactly
  like collection import; CSV/plain-text upload remains available without upstream access. A
  deck-specific 2000-row cap is enforced by every parser and again at the database boundary,
  and the synchronous response returns only the lightweight deck header; the full card DTOs are
  loaded through the normal deck-detail read after navigation.

- **The token list says what the deck makes, never how many to bring.** "Tokens to bring"
  (`GET /api/decks/{game}/{deck_id}/tokens`) is folded out of Scryfall's per-card `all_parts`,
  and upstream draws no distinction between "create a Treasure token" and "create X Treasure
  tokens" — both are one relation to one token printing. Any number of *tokens* the panel
  printed would therefore be invented, and would be read as a count a player could pack
  against. So the response counts the deck's **cards** instead (`source_count`, plus the
  sources themselves), which is the thing a player reasons from anyway, and a spec pins that
  the panel never words a token quantity. Reading rules text to recover the multiplicity was
  considered and rejected for the reason the bracket's signals are conservative: a wrong
  packing list is worse than a short one, and "create X" is unbounded in the general case.
- **Combos are a dataset, not a grammar — and "no data" is not "no combos".** "Does this deck
  have infinite combos?" (`GET /api/decks/{game}/{deck_id}/combos`, issue #683) cannot be
  answered from the catalog: a combo is a fact about how *several* cards interact, and nothing
  in any one card's text names its partners, so unlike the bracket signals and the card roles
  it is not a clause grammar but a curated database. Commander Spellbook's bulk export is
  synced into `combos` + `combo_pieces` (keyed by **oracle id**, so any printing matches) and
  read like the legality object — a provider fact, never inferred. Three consequences:
  the deck read reports `available: false` when the table is empty (an unsynced or opted-out
  self-host), because "this deck has no combos" from an empty table would be a confident
  wrong answer, the same stance `token_parts`' NULL takes below; a **template** piece ("any
  free sacrifice outlet" — a Scryfall query upstream evaluates and this app can't) always
  counts as one missing card, so a combo needing one is never reported complete rather than
  guessed at; and the one-card-short list is filtered to the commander's colour identity,
  since a deck can't add its way to a colour (upstream's "almost included by adding colours"
  bucket is deliberately not offered). **The bracket estimate does not read it.** Wizards'
  current definitions make a two-card infinite a bracket-4 signal, and reading the combo table
  would move the estimate from a *floor* toward a *verdict* — a change to `bracket.rs`'s stated
  contract (it never asserts a rung the cards don't rule out, and a false positive can cost a
  player several brackets) that the issue left as its own decision; the bracket's caveat now points
  at the combos read instead of claiming combos can't be seen. **Licensing and attribution:**
  Commander Spellbook's API documentation asks for sparse traffic and for credit with a link
  back; the backend that publishes the export is MIT-licensed. So the mirror origin is the only
  instance that fetches the ~650 MB export (a self-host imports the origin's compact re-serve,
  the Secret Lair stance), and it asks for it only every `COMBOS_UPSTREAM_INTERVAL_DAYS` (30, to the nearest tick) —
  a conditional daily GET would already be a bodiless `304` most days, but "sparse" is their
  word and combos change on the order of a set release, so the origin doesn't even
  revalidate in between; the cost is that a brand-new set's combos reach the panels up to a
  month late, which the interval knob exists to shorten, every combo on the wire carries its `commanderspellbook.com/combo/{id}`
  URL, every response carries `source` + `source_url`, and both SPA panels name and link the
  source. **The combo sync never fails the card-sync tick.** It is the first optional dataset
  (its own off-switch, reads degrading to `available: false`) whose mirror source legitimately
  answers `404` — an origin still on a pre-#683 build, or one that opted out — for as long as
  that holds; feeding it into `refresh_all`'s providers flag would have every self-host behind
  such an origin never record a completed tick (hourly full retries, no boot deferral, and on a
  fresh install neither the price backfill nor the fingerprint build spawned). So it is logged,
  left in `ingest_state` as `error`, and retried next tick — the sld-drops / fingerprint-import
  stance. The upstream export is one JSON document, not JSONL, so it is read through a purpose-
  built byte-level splitter (`spellbook::stream`) rather than `serde_json` — parsing 650 MB
  whole was never an option, and a general streaming JSON parser would be a dependency for a
  problem that needs only string boundaries and brace depth.
- **The bracket estimate reaches bracket 5, models no fast mana, and keeps Tutor as
  information (the December 2026 ladder).** Wizards' 2026-12-14 revision merged the old
  Optimized and cEDH rungs into bracket 5, *Unlimited* — "no restrictions at all" — and left
  mass land denial forbidden through bracket 4. Under the old ladder 5 was a statement about
  the metagame a deck is built for, so asserting it from a list would have been inventing a
  fact; now it is simply the rung where everything brackets 1–4 forbid is allowed, so a list
  holding mass land denial or more than six Game Changers *is* bracket 5 on its cards, and the
  floor says so. Bracket 1 stays out of reach: it shares bracket 2's card restrictions and
  differs only in intent, which no list shows. **Fast mana is a caveat, not a name list.**
  The new rules cap the *fast-mana* Game Changers (none at bracket 3, three at bracket 4), but
  Scryfall's `game_changer` is a plain boolean; telling Mana Crypt from Rhystic Study would
  mean a hard-coded list of names, which reproduces Wizards' curation instead of reading it
  (the stance in `analysis/signals/bracket.rs`) and goes stale silently on the next list
  change. Unseen fast mana can only push a deck *up*, so ignoring it keeps the estimate a
  valid floor, and a caveat at brackets 3 and 4 names what wasn't checked. **Tutor stays a
  category** even though no bracket limits tutors any more: the "every category always
  reported" contract (and the panel's fixed four chips, the MCP projection) would change
  shape for no gain, and a tutor count is still useful context — the description says it
  decides nothing, and a tutor on the Game Changers list already counts there. Extra turns
  stay guidance for the same reason as before: the rule is *intent* to take more than one,
  so more than one extra-turn card earns a caveat, never a higher number. The definitions'
  revision rides every estimate (`rules_as_of`, `rules_source`), because Wizards has said the
  brackets will keep changing (scheduled check-ins through 2027) and a number is only
  meaningful against the rules it was computed under.
- **`cards.token_parts` is nullable, and the NULL is load-bearing.** An empty array means "the
  catalog checked this printing and it makes nothing"; NULL means "this row hasn't been
  rewritten since the column arrived". They are different answers, and collapsing them would
  have every deck confidently report that it makes no tokens for as long as the catalog is
  stale. The migration deliberately does **not** backfill `[]`: the Scryfall import is
  version-gated on the bulk file's `updated_at` and that file is republished daily, so an
  instance deployed onto an existing catalog reports `unchecked_count > 0` for up to a day and
  then heals itself. The alternative — a full re-import forced by the deploy — would re-download
  ~500 MB on every instance to answer a question that answers itself by tomorrow.

- **"Add to collection" is additive and not idempotent — on purpose.**
  `POST /api/decks/{game}/{deck_id}/collection` (and its precon twin) adds the deck's counts *on
  top of* what the user owns, so a second call records a second copy of every card. Two
  alternatives were weighed and rejected: *set-to-at-least* (`max(owned, deck)`) cannot express
  buying a second copy of a precon you already own one of, which is the commonest reason to press
  the button twice; and de-duplicating would need a "which purchase" fact the API does not have.
  The honest reading of the request is "I bought another one", so the write says exactly that,
  and the SPA's confirmation dialog states the rule before anything is sent (the response also
  reports what landed, so a slip is visible and reversible from the collection). The write
  rides the collection importer's `merge` (`collection_import::merge_holdings`) rather than the
  per-card `PUT` so it inherits the foil-★ fold, the by-card aggregation and the single
  transaction; a deck's maybeboards are skipped for the same reason `needed` skips them — a card
  under consideration was not bought — while a precon's every board goes in, since all of it is
  in the box.

- **The cheapest printing is judged at the row's own finish split, not by cheapest single copy
  (issue #672).** The pricing breakdown (`GET /api/decks/{game}/{deck_id}/pricing`) prices each
  candidate printing as `usd × quantity + usd_foil × foil_quantity`, because the swap it
  suggests — `PUT …/cards/{id}/printing` — *preserves* that split. The Secret Lair drops' total
  asks a genuinely different question ("what would one copy of this card cost at its cheapest,
  any finish"), and answering it here would name a printing with a cheap foil and a dear
  nonfoil as the bargain for a nonfoil row and make the deck **dearer** after the swap. Two
  consequences follow from the same honesty: a printing unpriced in a finish the row holds is
  not a candidate at all, and a **saving is stated only when both sides are priced** — if the
  held printing itself has no price in a finish the row holds, its cost is a floor, and a
  saving measured off a floor could be wrong in either direction. Such a line still names its
  cheapest printing (that much is true), just without a number attached. Ties go to the held
  printing, so a row already holding the cheapest is never told to swap, and folded foil-★
  variants are excluded as candidates (their foil price is already copied onto the base, so
  they could only ever tie — and winning that tie would send a swap to a row no card grid
  shows). `null` means unpriced throughout, never `$0.00`.
- **The cheapest total is defined as `total − saving`, not folded independently.** Two separate
  folds of the same deck — one at held prices, one at cheapest prices — would each be defensible
  and would still let a line with an *unknown* saving move the second without moving the first,
  so the three published numbers could fail to add up in a way no reader could reconcile.
  Deriving `cheapest_total_usd` from the deck's own total (which is itself
  `summary.total_value_usd`'s exact `Valuation`, not a second computation of it) means the page
  can only ever show a coherent triple: the deck's value, what it would be after every *known*
  saving, and the difference — with an unknown-saving line moving the difference by nothing (its held value still counts in the first two, as it does in the header).
- **"Swap all" is the existing per-row printing write, batched in the client — not a bulk
  endpoint.** `PUT …/cards/{id}/printing` already validates that the target is the same gameplay
  card, preserves the finish split, merges counts when the target printing is already in the
  section, and serializes against count-set and section-move writes through the parent deck row.
  A bulk route would be a second place all four of those live, and the first place they could
  drift; it would also have to invent a partial-failure contract (one unrelated row gone stale
  fails the batch, or doesn't). So the SPA sends the same mutation per row, sequentially, and
  invalidates once at the end (`useChangeDeckCardPrintingsMutation`) — a swap-all of a deck's
  handful of swappable rows is a handful of small writes, each independently correct, and the
  read-only-key rule needs stating exactly once (the pricing read takes `AuthUser`; the write it
  suggests takes `WritableUser`, so a read-only key can see the savings and not take them).
- **`demand=max` is a mode on the shopping list, not a second list** (issue #762). "Four decks
  want a Sol Ring, I own one" is two questions — "what must I buy to build every deck at once"
  (`sum`, `needed 3`) and "what must I buy if I move cards between decks" (`max`, `needed 0`) —
  and both are folds over the same demand, supply and matching mode, so the second is
  `fold::shortfall`'s other arm rather than a fold that could drift from the first. Scoped to a
  deck, `max` judges the deck **alone** (`its demand − owned`), not as its share of the
  cross-deck shortfall the way `sum` does: under `max` the copies move to whichever deck is
  being built, so another deck's claim on them is exactly what the mode says to ignore. The
  **per-copy prices don't change with the mode** — `held_usd` is still the decks' own demand
  valued as held (every deck's unscoped, the scoped deck's scoped), only the `needed` it
  multiplies shrinks. Pricing the hungriest deck's own finish split instead was rejected: which
  copies are the missing ones is no more knowable when they move, a tie between two hungriest
  decks would need an arbitrary winner, and the same card's per-copy price would jump between
  modes for no reason a reader could see.
- **Shared cards are held cards two or more decks compete for — nothing else.** The contention
  read (`…/shared-cards`) deliberately leaves out a card held zero times (a purchase — the needed
  list's answer) and a card only one chosen deck runs in more copies than are held (a shortfall —
  `demand=max`'s answer), so the three reads partition the question instead of overlapping, and
  a deck row's "contended" marker always means another deck wants the same copies. It reuses the
  needed fold's reads (`needed/scan.rs`) but not its supply rule: the scope **is** the demand
  here (the decks going to game night), where the needed list's `deck_id` only filters what is
  reported against every deck's demand. It is **Analytics**, while the plain `…/needed` list it
  sits beside stays General: `needed` predates the class and keeps its budget (re-classing it
  would start refusing an existing page's reads); the new route has no such history and does
  the needed buy list's work, so it starts where that route already is. Each contending deck
  carries its external `card_ids` because the wire has no oracle id to match on — a deck page
  matches `(deck id, card id)` rather than re-deriving an identity client-side.
- **A deck snapshot is one serialized JSON text column, not two child tables** (issue #764).
  A snapshot is immutable and only ever read whole — the read, the diff and the restore all
  want every section and every card at once, and nothing ever queries *inside* one (no "which
  snapshots hold Sol Ring"). Mirroring `deck_sections`/`deck_cards` as `snapshot_sections`/
  `snapshot_cards` would buy indexes nothing uses, a second set of FKs and cascades to keep in
  step, and a migration every time a deck column is added; the document instead carries a
  version (`v`) so a later shape can still read today's rows. It is plain `text`, not a JSON
  column type, so it means the same thing on SQLite and Postgres. The price is that a stored
  payload is data the server must not trust blindly, so `SnapshotPayload::decode` validates it
  (section count and names, counts, duplicate rows) before a restore builds from it. Each card
  also carries its **name**: a snapshot can outlive a card row, and "1 card couldn't be
  restored" is useless without saying which.
- **Restore brings back cards and sections, never the deck header.** A snapshot answers "what
  was in this deck", and the header is not what a user rolls back: undoing last week's card
  changes should not also undo this morning's rename, a format the deck has since been moved
  to, its sharing (re-publishing or un-publishing a deck as a side effect of an undo would be a
  privacy surprise) or its folder. Keeping the deck row — and its id — also keeps everything
  keyed on it (life-counter records, the public URL, folder placement). The snapshot read shows
  the current header for the same reason.
- **Restore skips what no longer resolves rather than failing whole.** A card row can vanish
  between a snapshot and its restore (a catalog re-import); refusing the restore would make the
  snapshot useless for the one card that's gone, and inserting the dangling id would re-create
  an orphan row the deck page silently hides. So it is skipped and **reported** by name.
- **Separate manual and automatic budgets (25 / 5 / 5), refuse-vs-prune.** A manual snapshot is
  something the owner chose to keep, so hitting its cap refuses with "delete one first" rather
  than silently dropping one they meant to keep. An automatic snapshot is the app's safety net
  for its own destructive action, so it must never be refused (a restore can't fail because the
  user has 25 manual snapshots) and never eat into the manual budget — it prunes the oldest
  of its own kind instead (never the one being restored, so restoring an old undo point can't
  delete it). The caps are generous for a human and keep the per-deck row count bounded.
- **Automatic snapshots before a restore and before an assistant's deck edit — not before every
  edit.** Taking one before every card edit would turn five autos into "the last five clicks" —
  worthless as an undo point — and would put a whole-deck read and a payload write on every
  `PUT …/cards/{id}`. A restore is the one write that replaces the deck wholesale, so it gets an
  undo point (`auto`); the other is an assistant editing over MCP (issue #774), below. Others
  (e.g. before a replace-import into an existing deck) can join through `take_snapshot_in` if
  they ever exist.
- **An assistant's edits get a safety net of their own kind** (issue #774). An assistant can
  make a dozen confirmed deck edits in a minute, and "put it back how it was before you
  started" is the undo a user asks for — one snapshot *before the session of edits*, not one
  per call. So an MCP deck-contents write takes an `assistant` snapshot
  (`take_assistant_snapshot`) when the deck has none from the last half hour — at most one per
  half hour, the earliest of a session undoing all of it — returned as `auto_snapshot` so the
  assistant can say how to undo.
  - *A fixed window from the last assistant snapshot, not a sliding "quiet since the last MCP
    write".* The sliding rule needs to know when the deck was last edited by an assistant —
    per-process state (wrong on a second instance, lost on restart) or a new column written on
    every MCP edit. The newest `assistant` row's `created_at` is already in the table, checked
    under the deck-row lock in the snapshot's own transaction, so every instance agrees, two
    concurrent edits take one snapshot, and the rule is a pure function
    (`assistant_snapshot_due`) the tests drive by back-dating a row. The cost: a session longer
    than the 30-minute window takes a second snapshot mid-session — harmless, and the first one
    is still there (five kept).
  - *Its own kind and budget, not `auto`.* Sharing `auto`'s five would let a burst of assistant
    edits prune a restore's undo point — exactly the snapshot the user needs after a bad
    restore — and a restore prune an assistant's pre-session point. A third origin with its own
    cap (`MAX_ASSISTANT_SNAPSHOTS`) keeps each net intact; the SPA labels both "Automatic", the
    tooltip says which.
  - *MCP only.* In the web app the user makes each edit with their own hands and sees it; the
    assistant is the one actor who can change a deck in bulk on a misunderstanding. REST and the
    SPA take none (and no per-`PUT` cost lands on them), nor do the MCP tools that make a new
    deck (nothing to protect), touch only the header (a restore never brings it back) or are the
    snapshot tools themselves (`restore_deck_snapshot` takes its own undo).
  - *A failed capture skips the net; it never blocks the edit.* The capture's `validate` refuses
    a deck the payload can't represent (in practice only one raced past the section cap); for a
    manual snapshot that is a `422`, but refusing a user-confirmed edit because its *safety net*
    couldn't be taken would make the net the failure. So it is skipped (rolled back, prune
    included); a database error still fails the call, as any would.
  - *Its own transaction, committed before the edit's.* The edit cores open and commit their
    own transactions (and per item, for moves and swaps), so folding the snapshot into "the
    edit's" transaction would mean widening every one of them; a snapshot of a state the edit
    then fails to change is harmless (it equals the deck), whereas one rolled back with a failed
    edit would be gone the one time it mattered. A preview takes none — nothing changes, and a
    preview would otherwise spend the window.

## Binders

- **One row per copy per slot**, not a `(card, quantity)` row like a deck or holding: a binder
  *is* a physical arrangement, so the slot is the unit — placing, moving and swapping are row
  updates, "which page is my Sol Ring on" is a position, and a page is derived
  (`position / (rows * cols)`) so changing the page shape rewrites nothing. The cost is more rows
  (bounded: 1,080 slots × 100 binders per game, which is why the binder cap is a tenth of the
  deck cap).
- **Over-allocation is tolerated, not repaired.** When the collection shrinks below what linked
  binders hold we flag the excess (`missing_from_collection`) rather than delete slots or block
  the collection write: the collection and the binder are edited from different pages (and by
  imports), and silently emptying a slot someone arranged is worse than a visible badge. The
  answer is stable and per slot: the most recently placed copies are the covered ones and the
  oldest are flagged. Flagging the latest instead reads naturally for a shrink ("the last one
  in is the excess") but contradicts the charging rule: placing into an already
  over-allocated card with `add_to_collection` adds exactly the new copy (the user consented
  to that number, so the older shortfall is never charged), and oldest-covered would hand that
  copy to an older slot — reporting "added to your collection" beside a freshly placed slot
  still flagged. Newest-covered keeps every placement's own slots covered and moves no other
  slot's flag; which older slot wears a flag after a shrink is arbitrary either way, and the
  missing count is the same under both.
- **`linked` is immutable.** Flipping a standalone buy list to linked would need every slot
  re-judged against the collection (refuse? add?), and flipping linked → standalone would
  silently free allocation; both are cleaner as "make a new binder".
- **Placing with `add_to_collection` writes the collection through the adjust engine on the
  binder's transaction** — the same statements and side effects as `…/cards/{id}/adjust`, so a
  binder can never leave a slot without its copy (or a copy without its slot) and no second
  collection write path exists. It rides the General rate class: each copy is one adjust's work
  and the batch is capped at 100.
- **Import gaps are persisted reservations in their own table** (`binder_reservations`), not
  positional gaps or placeholder rows. A bare positional gap (just skip slots) is forgotten the
  moment anything lands near it: the next position-less placement fills the hole with the wrong
  card, and a later "add the cards I just bought" can't find where they belong. A placeholder
  `binder_cards` row (`card_id` + a "reserved" flag) would remember, but breaks "one row = one
  physical copy" — every copy reader (counts, value, the linked allocation, `missing_*`, the
  containing lookup, previews) would need a filter, and one forgotten filter silently counts a
  card the owner doesn't have. A separate table keeps every existing copy reader correct by
  construction; the price is that the writers that land a card (placement, move, import) must
  release a reservation, which `reservations::release_slots` centralises.
- **One entry per set printing** (the grid rows, foil-★ folded), not per oracle card: a set
  binder is a collector's master set — the showcase and borderless printings are the point —
  and the grid is the definition the set page and "what am I missing" already use, so the
  binder and the missing list can never disagree on what completing the set means. A product
  has no copy counts in its contents (only `contains` is guaranteed, the sealed wording rule), so
  it is one entry per distinct card.
- **A standalone binder can't `fill: "owned"`.** "Owned" reads the collection, and a standalone
  binder's whole contract is that it never does (a buy list to share is the cards you *don't*
  have). Quietly treating it as `all` would surprise; a 422 says why.
- **No truncation.** An import that doesn't fit under the 1,080-slot cap is refused whole with
  the numbers (needed vs available), never cut at the cap: half a set laid out in collector order
  looks complete and isn't, and the remainder couldn't be appended in the same order later. The
  dry run reports `fits` so the client can offer a smaller start (a new binder) first.
- **`start` defaults to `next_page`**: an imported set reads as its own section of the binder,
  beginning on a fresh page, the way a collector files one; `next_slot` packs tight on request.
- **The import is the `Import` rate class; the dry run `Analytics`.** One import writes up to
  1,080 slots (and, linked, reads + locks the collection rows of every entry) — import-sized
  work — while the dry run is the same plan without the writes, repeated as the user toggles
  options, so the roomier analytics bucket. Create-with-import shares the create route's path,
  so it charges `Import` in-handler rather than letting a body flag dodge the class.
- **The MCP binder tools are five, not the whole surface.** An assistant can list and read
  binders, find which binder holds a card, fill the gaps from the collection and wish for the
  rest (plus `get_buy_list`'s `binder` source) — the questions people ask a binder ("where is my
  Rhystic Study?", "what's left to finish my set binder?"). Creating, placing, removing,
  reserving, importing and arranging stay in the app: they are layout work a person does
  looking at the pages, each would cost tool-list bytes on every connection, and a wrong
  placement is easy to make and tedious to describe back. `find_binders_with_card` matches
  **any printing** while the card page's REST lookup matches the exact one: an assistant's card
  id is usually the newest printing of a name (search_cards' default), so exact matching would
  answer "not in any binder" for the copy the user actually owns — one core, the match a
  parameter, so the two can't drift.

## Preconstructed decks (issue #363's catalog sibling)

- **The grouped listings ship every deck in a group, uncapped — deliberately.** A review
  flagged `GET /api/games/{game}/precons/groups?group=type&page_size=100` returning ~788 KB
  (every deck header in the game, `Jumpstart` alone holding 570) and buffered again in memory
  by `conditional_request_layer` to compute its `ETag`. A per-group preview cap was tried and
  **reverted**: it bought little on any path a user takes and cost the thing the page is for.
  The numbers behind that call:
  - The SPA asks for **8 groups a page** (`PRECON_GROUP_PAGE_SIZE`), not the server's default
    of 20, and by-deck-type is offered only on a **set-scoped** route — so the largest request
    the app itself can make is one set's decks, not the whole game's. Measured against the full
    MTG catalog (2,274 decks), raw / gzipped:

    | request | raw | gzip |
    |---|---|---|
    | `group=set&page_size=8` (the browse) | 38 KB | **6 KB** |
    | `group=type&page_size=8&set=msh` (a 70-deck set page) | 24 KB | **4 KB** |
    | `group=type&page_size=100` (hand-crafted, not reachable from the SPA) | 788 KB | 124 KB |

  - These are anonymous `PUBLIC_CATALOG_CACHE` reads (`s-maxage=3600`, plus
    `stale-while-revalidate`), so a shared cache absorbs the repeats. Note the **origin does not
    compress** (there is no compression layer in `router.rs`) — the gzip column is what an edge
    that compresses would put on the wire, so it is a statement about the CDN, not about
    origin→edge transfer.
  - Truncating meant a group heading saying "570 decks" above 24 tiles, which needs a
    "view all" affordance, a second uncapped endpoint to link to, and a `deck_count` that no
    longer means `decks.len()` — complexity on every client to save bytes on a cached path.
  A test pins the uncapped contract (`a_group_ships_every_deck_it_counts`), so reintroducing a
  cap is a deliberate act with a failing test attached rather than a silent regression. If this
  ever does need bounding, bound it where the cost actually is — the origin's ETag buffering —
  rather than by lying to the client about how big a group is.

## Comprehensive Rules (issue #761)

- **Vendored, not ingested — the keyword glossary's reasoning, one level up.** The CR changes
  when Wizards publishes a new dated file (a handful of times a year), not when the catalog
  syncs, and the file's URL changes with every release (`MagicCompRules 20261106.txt`), so a
  runtime ingest would have to scrape the rules page for a link, add an outbound host, an
  `ingest_state` row and a failure mode — for text that is better reviewed as a diff anyway.
  Instead the file is committed **byte-for-byte** (BOM, CRLF and all; a `.gitattributes`
  stops git normalising it) and embedded with `include_str!`, so an update is
  `scripts/update-comprehensive-rules.sh` + `cargo test` + a PR, the parser's tests run
  against exactly what ships, and a fresh self-host (or `SEED_DUMMY_DATA`) answers rules
  questions before any sync. The cost: a new CR reaches an instance only with a release,
  and the binary carries ~1 MB of text.
- **Parsed lazily, not at boot.** The first read of `/rules`, `/rules/{number}` or the keyword
  glossary (which links each keyword to its rule) builds the in-memory index — ~90 ms
  measured in an unoptimised test build — and nothing forces it earlier; a boot that never serves
  a rules or keyword read never pays it.
- **The served text keeps the CR's typography; only the search folds it.** Curly quotes,
  apostrophes and em dashes are the publisher's text and what a citation should reproduce, so
  `text` is untouched; the search folds case, quotes and dashes on **both** sides so a typed
  `can't` still finds `can’t`.
- **The search anchors words at word starts and folds plurals — a deliberate departure from the
  name searches' plain substring.** The every-word rule (and its 32-word split, shared through
  `handlers::shared::search_words`) is kept, but over prose an unanchored substring floods:
  `layers` is inside every `players` (~1,500 lines), which document order would rank above the
  layer rules. Matching at word starts, with singular and plural matching each other, puts the
  glossary's `Layer` and `613.1`'s layers first. The fold runs both ways: a plural query also
  tries its singular (`layers` → `layer`, `abilities` → `ability`), and a singular in
  consonant + `y` also tries its `-ies` plural (`ability` → `abilities`, so `triggered
  ability` finds `603. Handling Triggered Abilities`) — every other regular plural already
  starts with its singular, so the word-start match covers that direction alone; a test pins
  `ability`/`abilities`, `copy`/`copies` and friends to the same entry set over the vendored
  file. Irregular plurals (`life`/`lives`) are not folded. Headings and glossary terms outrank body text because a
  question names a concept (`state-based actions` → `704`), and a query that is itself a rule
  number answers that rule first.
- **The lookup inlines a whole subtree only while it is small.** A rule's descendants range
  from none to section 7's ~1,600 entries (~420 KB). Under 32 KB of descendant text the lookup
  answers every descendant (all of `100`, all of `707`'s ~23 KB, all of Trample's subrules);
  above it, and for any section (a contents node), direct children only with their own
  `child_count` and `descendants_omitted`. Only `701` and `702` (72 and 196 headings) cross
  the bound in the 2026-11-06 file. A test walks every number in the vendored file and pins
  each serialized lookup under 64 KB.
- **One response shape for contents and search.** `/rules` always carries the table of
  contents (~7 KB) beside any hits, so the browse page renders both from one cached response
  and a client never branches on shape; the search's `total` is exact (the whole rulebook is a
  few thousand in-memory entries), unlike the universal search's over-fetched `has_more`.

## "What can I build" — the precon ranking (issue #762, part 2)

- **An in-memory fold over a memoised catalog side, not one grouped SQL join — measured.** The
  ranking compares every precon's deck proper (~2,300 decks, ~195k rows) with a whole
  collection. Two shapes were built and timed on one fixture: 2,300 precons / 194,960
  deck-proper rows (197,090 with sideboards) over 93,999 printings of 30,000 identities (rows
  padded to ~2 KB so the `cards` heap is a realistic 184 MB, not a narrow toy), against a
  40,000-holding collection (plus 25,000 other users' holdings), each backend warm, timed from
  `curl` against the **release** binary or with `\timing` / Python's `sqlite3` for the bare SQL:

  | | SQLite 3.x (file) | Postgres 16 (local, default config) |
  |---|---|---|
  | (B) one grouped SQL join — supply ⋈ per-precon identity demand ⋈ a cheapest-printing CTE, every request | ~1.0 s | ~1.6–1.9 s |
  | (B) the same without the money columns | ~0.62 s | ~0.50 s |
  | (A) fold in Rust, catalog side folded **per request** (rows 1.37 s / 0.48 s + cheapest 0.59 s / 0.33 s + fold 0.2 s, then the per-user part) | ~2.6 s | ~1.2 s |
  | (A) catalog side **memoised**: a page that misses the response cache (collection scan 0.27–0.39 s / 0.13–0.15 s + fold, filter, sort ≤ 0.06 s / ≤ 0.02 s) | **~0.32–0.37 s** | **~0.14–0.16 s** |
  | a response-cache hit | ~3 ms | ~6 ms |

  The caller-independent half — reading every decklist joined to its cards and pricing every
  identity it runs — is ~80% of an uncached request and changes only when the precon tables are
  rebuilt or a sync tick moves card data, so it is folded once per process and shared
  (`collection/buildable/catalog.rs`). What is left per user is the collection scan the needed
  list already pays. The grouped join can't be split that way (the join *is* per user), would
  have re-stated the valuation's price parsing and the basic-land test in SQL (a second
  definition of each, per dialect), and costs more per request on both backends. Postgres was a
  real local server here (`pg_ctlcluster 16 main start` in the dev container), not a plan
  reading; production's smaller, I/O-bound Postgres will be slower in absolute terms for both
  shapes, which only widens the gap — the memo's cold fold runs once per sync tick per replica,
  the join on every miss. No index was added: the catalog side is a full read by design, and the
  per-user part rides `idx_collection_items_user_game_card` like every collection scan.
- **Keyed on what can change it, with the body TTL as the backstop.** The memo is keyed on the precon
  catalog's version — `MAX(precon_decks.id)`: the sealed sync rebuilds the tables wholesale and
  both backends hand out ever-increasing ids (`AUTOINCREMENT` on SQLite, a serial on Postgres),
  so every rebuild moves it — and on the game's analytics price epoch, which every pass that
  writes card prices or rows bumps. Keyed on the epoch alone, a rebuild would show stale decks
  until the end of the tick (the epoch is bumped after all passes); keyed on the version alone,
  prices would freeze. The version is also in the response-cache key, for the same reason. A
  degraded Redis (no epoch to read) skips the memo rather than guessing a version — slower, never
  wrong — the analytics cache's own stance. The keys are what invalidate it; it is also aged out
  after the analytics cache's `BODY_TTL` (1 h), because the epoch is only as reliable as that cache:
  a failed bump (logged, not retried) or a Redis counter that reset and climbed back would
  otherwise leave a pre-tick fold serving every recomputed page until the next tick, where the
  cache itself is safe only because every body expires within the TTL. An hourly refold is ~1–3 s
  per replica. Concurrent misses wait on one fold (the per-game slot
  is an async mutex held across it); a cancelled leader just drops the lock. The memo holds slugs,
  never ids, and a fold reads the slugs in the same statement as the rows (the row query already
  joins `precon_decks`), so a fold racing a rebuild reads the old precons or the new, never old
  slugs over new rows (which would drop every precon) nor one precon's numbers under another's
  tile. A fold during which the catalog version moved is served to its own request but not
  memoised, so the requests still queued on the old version refold rather than share it.
- **The ranking is cached per page; the detail is not cached.** The ranking body is the exact
  bytes the route serves (`analytics_cache`, Collection surface), so MCP decodes the same bytes
  (`Page`, `BuildablePrecon` and the precon tile derive `Deserialize` for that) and a page is one
  key — a new filter or page is one collection scan, not a re-fold of the catalog. Caching the
  per-user fold of *every* precon instead (one key per user, every page a hit) was considered:
  ~60–140 KB a user against the in-process body cap of 256 entries is tens of MB, for a read that
  costs ~0.15 s on a miss. The detail and buy list read one precon (≤ ~100 rows) and are the
  needed list's per-request shape; they fold their own rows through the ranking's builder, so a
  row and its detail agree by construction (tested equal), and they read no memo at all.
- **Copies, capped per card, over the deck proper; basics reported, not ranked.** Distinct-card
  counting was the alternative: it would call a deck of 30 Forests and 69 singletons that holds
  one Forest "70/70 owned". Copies with `min(held, wanted)` per identity answer the question a
  player asks ("how many more cards do I need?"), and match `missing_count` to the buy list's
  quantities. The sideboard is out because it is out of `card_count` and the tile price — the
  deck you build is the deck the tile describes. Basic lands are kept in every count (they are in
  the box, and in the buy list) but out of `share`, because a third of every Commander deck is
  basics anyone can fill, and ranking by a share they inflate floats land-heavy decks to the top;
  "basic" is the deck analysis's own type-line test rather than a list of names, so snow basics
  and Wastes follow it.
- **The user's own decks are not subtracted.** The needed list compares every deck's demand
  with the collection because it answers "what must I buy to build *all of these*"; this answers
  "which precon is closest to what I own". Subtracting the decks' demand would make the answer
  move with every deck edit and would need its own `sum`/`max` choice — a different, later
  question (ranking the user's own decks by % owned is a follow-up of #762, not this read).
- **`sort=cost` puts a floor after every known total.** A precon whose missing cards include
  one with no price has a cost that is only a lower bound; sorting by that bound would rank a
  list of forty unpriced cards as "free". Known totals first (cheapest up), then floors, then
  the lists with no price for **any** missing card — those have no floor at all, and reading
  their `null` as a $0 floor would put them ahead of every real one (fewest unpriced first).

## Data ingest & datasets

- **Card data import:** runs in the background on boot, streaming Scryfall's
  `default_cards` bulk file (~550 MB gz) line-by-line and upserting paper cards in
  batches (~100k rows, ~30s, bounded memory). It's idempotent and version-gated
  (`ingest_state.source_updated_at`), so reboots are cheap; a run that imports zero
  cards is recorded as `error` (not version-locked) so it retries next boot. A
  background task re-runs the import every `SYNC_INTERVAL_HOURS` (default 24 = daily)
  to pick up newer prices/sets without a restart; because it's version-gated, a tick
  with no upstream change costs just the small bulk-data catalog fetch. The tick
  schedule anchors to the **start** of the last *completed* tick (persisted in `ingest_state`,
  `catalog::sync_state`): a restart soon after a success defers the re-import by the
  interval's remainder, while a tick that errored or timed out records **nothing** and
  retries within the hour — so restarting after a failure still forces an immediate
  re-import. It used to count from the tick's completion, so each tick came later by the last
  one's duration: with an hour-long tick, production's sync slid from 18:20 to 23:20 UTC in
  four days (December 2026) and would have gone round the clock, through the busy hours and
  the database's backup alike. `SYNC_TIME_UTC` pins the time of day (`catalog::sync_schedule`).
  It has **no default hour**: every self-host reads the same public mirror, so a shared default
  would send them all there at once, where start-anchoring leaves each at whatever hour it
  first synced. The price is that without it a late retry does move the following days' ticks
  (to that retry's start), while with it they return to the slot. A bad time, or an interval
  that doesn't divide 24, refuses to boot rather than quietly syncing at another hour. A slot
  that passes while a tick is still running is dropped (that tick's data is newer than the
  slot asked for); one missed while the server was down is caught up at boot. Set `SYNC_INTERVAL_HOURS=0` to keep the old startup-only behaviour. `default_cards` is
  English-or-sole-language and **paper-only**
  (digital Arena/MTGO printings filtered out); switch datasets/filters in `scryfall/`.
  The parser assumes Scryfall's one-object-per-line bulk format; per-line length
  isn't capped, so a format change to a single-line array would not be parsed safely
  (it'd hit the zero-card guard but only after buffering).
- **Tagger art tags (issue #140):** the `art:`/`arttag:`/`atag:` search filters are backed
  by Scryfall's `art_tags` bulk file (~40 MB, refreshed daily; official, so no scraping and
  no mirror-origin special-casing — consumers pull it through the generic
  `/api/mirror/scryfall/file/art_tags` route like any bulk file). Design choices, in order
  of consequence:
  - **The tag hierarchy is expanded at ingest, not at query time.** The bulk file carries
    only *direct* taggings — a parent tag like `animal` has none of its own — but Scryfall's
    own `art:animal` matches every descendant's artwork. We materialise that: each tagging
    also writes a row per ancestor tag, so the search compiles to a single indexed `EXISTS`
    probe on `card_art_tags (game, tag_slug, illustration_id)` — no recursive SQL, nothing
    dialect-sensitive, cheap on the weak prod Postgres. Cost: ~2× rows (~1M total after
    scoping to stored artworks — trivial next to price history) rebuilt wholesale on each
    changed tick inside one transaction (same atomic-swap + zero-row wipe-guard contract as
    rulings; `card_art_tags.id` is i64 because the daily rebuild would exhaust an i32
    Postgres sequence in a few years). The version gate folds the **card dataset's**
    imported version in beside the tag file's `updated_at` — the mapping derives from both
    inputs, so a card re-import (new sets → new artworks) rebuilds it; and an empty card
    catalog (fresh DB, failed card import) **defers** the import without stamping the
    version, so it can never latch empty tables as "complete".
  - **`card_art_tags` carries two indexes, one per read shape.** The `art:` search probes
    `(game, tag_slug, illustration_id)`; the card page's "Artwork tags" panel asks the
    *transpose* — every tag on one artwork — and rides `m..066`'s
    `(game, illustration_id, tag_slug)`. Both are three-column and cover their query, and
    the third column on the second one is **load-bearing, not padding**: SQLite is the
    default backend and this schema never runs `ANALYZE`, so with no `sqlite_stat1` every
    index gets the same fixed row estimate and a *non*-covering `(game, illustration_id)`
    loses to the covering search index — the planner then index-only-scans the whole
    `game = 'mtg'` partition. Measured on ~1M rows: 76 ms per request two-column versus
    0.01 ms three-column. Cost of the second B-tree: the once-daily wholesale rebuild
    roughly doubles its index-write work (measured ~4.6 s → ~4.9 s per 1M rows locally;
    a slow prod disk will feel it more). Accepted — it is a version-gated background tick,
    and the alternative (reordering the *search* index to serve both reads, saving the
    B-tree entirely) measurably slowed the shipped `art:` probe. Any third read shape here
    should reuse one of these two orders rather than add a third index.
  - **Tag slugs are denormalized onto the mapping rows** (no join to `art_tags` on the hot
    path). Scryfall warns slugs can drift — the durable id is stored in `art_tags` — but the
    wholesale daily rebuild self-corrects any drift, so v1 trades referential purity for the
    flat probe. The `art_tags` metadata table exists for the SPA's autocomplete/tag-browser
    (`GET /api/games/{game}/art-tags`); tags whose expanded artwork set is empty (digital-only
    art, empty branches) are dropped entirely so the browser never offers a zero-result tag.
  - **Not stored (deliberately):** tagging `weight`s/annotations (Scryfall search ignores
    them for plain `art:`, and an ancestor-expanded row has no single meaningful weight) and
    tag `aliases` (1.3k across 11.4k tags; revisit if users ask).
  - **Known limitation — multi-face artworks:** `cards.illustration_id` is the catalog's
    flattened artwork id (first face carrying one), so a tagging that applies only to a
    non-first face (a transform card's back-face painting) is dropped at ingest and `art:`
    won't match that card, where Scryfall would. Fixing it needs per-face artwork identity
    on `cards` — it equally affects `unique:art` grouping — and is deferred with that work.
- **Tagger oracle tags (issue #760):** `otag:`/`oracletag:`/`function:` — what a card *does*
  (`ramp`, `spot-removal`, `card-draw`) — come from the sibling `oracle_tags` entry of the
  same bulk catalog (~4.6k tags), read off the tick's one `BulkCatalog` right after the art
  pass and mirrored through the same generic `/api/mirror/scryfall/file/{kind}` route.
  Everything above carries over, because it is **the same code**:
  - **One engine parameterised by tag kind, never a fork.** `scryfall/tags/` is the art-tag
    module generalised over a `TagKind` (`kind.rs`: the dataset and its own `ingest_state
    (mtg, <dataset>)` row, the line `type` kept, the `cards` join column, the two tables) with
    the marker types `ArtTags` / `OracleTags`; parsing, hierarchy expansion, the version gate,
    the deferral, the wipe guard, the one-transaction swap, the dummy seed
    (`scryfall/dummy/tags.rs`), the search leaf (`tag_leaf::<K>`), the HTTP cores
    (`handlers/catalog/tags.rs`) and the MCP lookup (`tools::tag_lookup`) are each written
    once. A second copy would have been ~400 lines that drift on the first fix; the price is
    a trait with associated entity types where a plain module used to be.
  - **Keyed on `oracle_id`, its own tables.** `oracle_tags` + `card_oracle_tags` (`m..091`)
    mirror the art tables' shape — unique `(game, tag_slug, oracle_id)` for the probe,
    the covering transpose `(game, oracle_id, tag_slug)` created up front (the lesson of
    `m..066`), an i64 id — rather than one table with a `kind` column, which would widen
    every index and every probe for no shared read. The `cards` side of the semi-join was
    already indexed: `m..009`'s `idx_cards_game_oracle_id (game, oracle_id)`, which the
    "other printings" lookup rides, so no new `cards` index. Scryfall leaves the top-level
    `oracle_id` off `reversible_card` printings (it lives per face); issue #769 fills the
    column from the first face rather than giving tags a side column, so those printings
    carry their card's tags — and, with the same id, their `/prints` siblings, rulings and
    combos — as full members of the card's oracle group (`docs/invariants.md`, *Cards*).
  - **A separate DTO (`OracleTagEntry`).** The rows share one shape and one core, but an
    oracle tag's `count` is distinct **cards** where an art tag's is artworks; one DTO would
    document one of them wrongly, so each kind maps the shared `TagRow` onto its own.
  - **The deck analysis roles panel is deliberately unchanged.** `analysis/signals/` keeps
    its own clause grammar over the rules text: it is provider-free (it answers on an
    instance that never synced Tagger) and declines when unsure, whereas oracle tags are
    community data with their own coverage and opinions. Mixing the two would make a role
    count depend on which dataset happened to tag a card; tags as a suggestions candidate
    filter is a possible follow-up.
- **Sealed products (TCGCSV):** sealed-product price tracking is **built** — a TCGCSV
  provider (`crate::tcgcsv`) feeds the `products` + `product_price_history` tables and the
  public `/api/games/{game}/products*` endpoints (`handlers::catalog::products`). [TCGCSV](https://tcgcsv.com)
  is a free, keyless daily mirror of TCGplayer's catalog + prices; TCGplayer category id
  `1` is MTG, the only game synced. Two features live in the module:
  - **Daily sealed-product sweep** (`tcgcsv::ingest` + `tcgcsv::price_history`): fetch
    every group (`/tcgplayer/1/groups`), then per group its products + prices, keep only
    the **sealed** products, classify each into a coarse `product_type`, and upsert them
    with current market prices. The same pass **deletes** stored products the feed has
    since reclassified as single cards: preview-season card listings often arrive with no
    `extendedData` at all — indistinguishable from sealed under the `Rarity`/`Number`
    rule — get swept in, and would otherwise sit on the sealed set pages forever once
    TCGCSV backfills their card attributes (The Hobbit shipped dozens). Deletion keys on
    the feed's *positive* card signal, never on absence from a response, so a short fetch
    can't wipe good rows; price history cascades away, and holding/alert links are
    FK-less + orphan-tolerant. The sweep's own derivation tag
    (`SWEEP_DERIVATION_VERSION`) folds into the version gate so a deploy that changes
    sweep logic forces one full re-sweep; a companion daily `snapshot_prices` captures one
    `product_price_history` row per `(game, product, day)` from the already-committed
    `products` rows (so the series stays continuous even on a tick where the version-gated
    sweep is skipped — the same rationale as the Scryfall card snapshot). The whole sweep
    is **version-gated on TCGCSV's `last-updated.txt`** (an `ingest_state` row keyed
    `(mtg, tcgcsv_products)`), so an unchanged day costs one request. Requests are paced
    ~100 ms apart — a full sweep is ~900 requests, well under TCGCSV's ~10k req/day budget.
    Wired into `catalog::refresh_all` / `catalog::snapshot_all` alongside the card sync.
  - **Gap-aware historic price backfill** (`tcgcsv::backfill`, opt-in via
    `PRICE_BACKFILL_ENABLED`): walks TCGCSV's daily price *archives* (one solid-PPMd `7z`
    per day since **2024-02-08**) and fills `card_price_history` **and**
    `product_price_history` for the days the daily snapshot missed. It was originally a
    one-shot gated on its `ingest_state` row, which made the 2026-08 outage's missing
    days unrepairable (issue #655): the snapshot only ever writes *today*, and the
    one-shot's forward-only resume cursor could never revisit a day behind it. Now every
    run plans its own walk (`tcgcsv::gaps`): one `GROUP BY as_of_date` count per history
    table, walking exactly the days whose count is zero (absent) or under a quarter of
    the table's median nonzero day (partially written). The threshold is deliberately
    lenient because a *healthy* filled day legitimately counts low — TCGCSV fills are
    **USD-only** (no eur/tix) and cover only TCGplayer-joinable priced entities, and the
    catalog grows over time — and a too-tight threshold would re-fetch such days on
    every boot, forever. So the backfill is idempotent + self-healing: it's spawned
    every boot, a no-gap run costs two count queries, a crash mid-walk needs no cursor
    (a filled day stops being a gap), and a future outage's gaps fill themselves. Gaps
    before 2024-02-08 or outside `PRICE_BACKFILL_DAYS` are logged as unfillable rather
    than silently narrowed; a day whose archive 404s (never published) stays a
    zero-count gap and is re-probed each run — one cheap 404 per boot. Product-side gap
    detection is skipped while `products` is empty (the join map would match nothing,
    so an all-zero product history proves nothing — and would otherwise re-walk the
    whole window every boot). It **never overwrites** an existing
    `(game, card/product, date)` row (`ON CONFLICT DO NOTHING`), so a real daily
    snapshot always wins over a historic fill; the `(mtg, tcgcsv_price_backfill)`
    `ingest_state` row is observability + error bookkeeping only. `PRICE_BACKFILL_DAYS`
    (`0` = every archive day, `N` = only the most recent N) bounds the walkable window.
    Off by default because a first walk is slow and hits an external service.
  - Trade-offs: (1) **Classification is derived, not fed** (`tcgcsv::classify`, pure +
    unit-tested) — neither "sealed vs. single card" nor product *type* is a structured
    field in TCGCSV. Sealed-vs-card follows TCGCSV's own guidance: a product with a
    `Rarity` or `Number` entry in its `extendedData` is a card, sealed products have
    neither (a `UPC` entry corroborates but isn't required). Product `type` is derived by
    **ordered keyword matching over the product name** (most-specific prefix first, so
    "Collector Booster Pack" never falls through to plain "Booster Pack"), into a small
    fixed vocabulary (`collector_display`/`collector_pack`/`play_*`/`set_*`/`draft_*`/
    `prerelease`/`commander_deck`/`secret_lair`/`bundle`/`case`/`starter`/`display`/`pack`),
    with `"other"` as the catch-all — kept small + cheap so `product_type` powers a plain
    equality filter. A renamed/novel product shape can misclassify or land in `"other"`.
    (2) The archive decode is **CPU-bound and buffered**: each day's `7z` is a *solid* PPMd
    block, decompressed on a `spawn_blocking` thread and read **in entry order** (every
    entry's stream fully consumed even when skipped, to keep the decoder aligned) —
    single-day, bounded, but not streamed across days. A single malformed prices file is
    logged + skipped rather than aborting the day. (3) TCGCSV blocks generic User-Agents,
    so the backfill needs a descriptive `TCGCSV_USER_AGENT` (defaults to the Scryfall UA
    fallback). Prices are **USD only** (TCGCSV carries no eur/tix). **MSRP** (issue #296)
    is a different provenance again: no feed carries sealed-product MSRP (neither TCGCSV nor
    MTGJSON), so the `products.msrp` retail list price comes from a **committed, curated
    map** (`tcgcsv::msrp`'s `msrp.json`, keyed by TCGplayer product id — the same
    embedded-JSON-where-upstream-is-missing pattern as `mtgjson::fallback` below), applied
    in the product upsert and `null` for anything not listed. Its content hash folds into
    the products sync's version gate, so editing `msrp.json` re-applies on the next sync
    even when TCGCSV itself is unchanged. Product images and the
    price-history `?range` downsampling reuse the same image-proxy + `pricing` helpers as
    the card endpoints; the products list uses a plain case-insensitive name substring for
    `q` (not the Scryfall search compiler — products aren't cards), and set names resolve
    against `card_sets`, degrading to `None` when a product's group has no matching set.
- **Dataset mirror (issue #192):** by default a self-host pulls the three big dataset
  files (Scryfall bulk cards + sets, MTGJSON `AllPrintings`, TCGCSV catalog/prices/
  archives) from a **TCGLense mirror** (`DATASET_MIRROR_URL`, default
  `https://tcglense.com`) rather than from the upstream services — it offloads those
  providers, rides the mirror's CDN, and needs none of the bot-walled providers'
  User-Agents. The `datasets::SyncSource` seam is the single place that decides
  upstream-vs-mirror; set `SYNC_FROM_UPSTREAM=true` to fetch from the real services (the
  mirror host's posture). Serving the mirror is separate: `MIRROR_ENABLED=true` exposes
  `/api/mirror/*` (`handlers::mirror`), which **streams each file from upstream on
  demand** (no disk persistence — the same fetch-and-serve model as `CDN_MODE`) and sets
  CDN-cacheable headers so a fronting CDN absorbs the repeats — but only once a Cloudflare
  **Cache Rule** marks `/api/mirror/*` edge-eligible; Cloudflare bypasses `/api/…` by
  default, so the deploy guides fold the mirror into the *honor-origin* catalog rule
  ([`self-hosting.md`](./self-hosting.md#behind-a-cdn-cloudflare) *Behind a CDN*), and without that rule every consumer pull re-streams from
  upstream. It's off by default so an
  ordinary self-host doesn't become an open proxy to the upstreams; the public mirror
  runs `MIRROR_ENABLED=true` + `SYNC_FROM_UPSTREAM=true`. Trade-offs: (1) the mirror
  fetches on the shared gzip-decoding client, so the Scryfall/TCGCSV JSON is re-served
  **decompressed** (a CDN re-compresses egress; MTGJSON's `.gz` + TCGCSV's `.7z` pass
  through as opaque bytes) — bounded-memory streamed, but the origin→CDN fill transfers
  the uncompressed size once per cache period, and because that decompressed Scryfall bulk
  file is large and steadily growing, watch it against Cloudflare's max cacheable object
  size (512 MB on the Free/Pro/Business plans), above which the edge silently bypasses
  that one route and re-streams it on every pull; (2) the bulk-**file** cache TTL is
  deliberately **shorter** than the bulk-data **catalog** TTL, so a consumer can never
  read a fresh `updated_at` while the CDN still holds a stale file (which it would then
  stamp as current and never re-pull) — a guarantee that holds only while the CDN honors
  each route's `s-maxage`, which is why the deploy rule keeps the mirror under
  *honor-origin* and never a fixed Edge TTL (one fixed TTL would collapse the file and
  catalog windows into one and could invert the guarantee); (3) TCGCSV's dated price
  **archives** are the one mirror route cached **`immutable`** (a year), because
  `archive/tcgplayer/prices-{date}.ppmd.7z` is fixed once published — unlike the live JSON
  beside it, which re-describes a moving catalog. The short meta TTL was actively wrong
  there: the historic price backfill (`tcgcsv::backfill`) walks ~900 archive days on a
  first run and **each day is a distinct URL fetched once per walk**, so no shared cache
  ever serves a repeat *within* one walk, and a one-hour TTL has long expired before the
  next self-host walks — so the mirror re-fetched every archive from TCGCSV for every
  consumer that backfilled, spending TCGCSV's ~10k/day courtesy budget under the *mirror's*
  User-Agent and IP (`tcgcsv_proxy` sends its own UA, not the consumer's). The year-long
  edge cache also absorbs the gap-aware backfill's later healing walks (issue #655) — a
  re-walked day re-serves from the edge instead of re-hitting TCGCSV. Pinning a
  *missing* day is not a risk: a day TCGCSV hasn't published is a `404`, which
  `public_cache_layer` marks `no-store`; (4) MTGJSON stays ETag-gated end-to-end — the
  mirror forwards `If-None-Match` and relays the upstream `304` (its cache is
  `must-revalidate`), so an unchanged file is still a cheap conditional; (5) the mirror
  is a public read proxy to fixed upstream hosts with `kind`/path inputs sanitised
  (host-locked, no traversal), but — like the image proxy — has no per-IP rate limit or
  bandwidth budget yet, so it carries the same open-proxy abuse posture noted under
  "Image caching".
- **Dummy catalog seed:** `SEED_DUMMY_DATA=true` makes `tasks::start` **await**
  `catalog::seed_all` (no network, no images) before serving, populating a small
  deterministic fake catalog (a few MTG-flavoured sets — including a parent/child
  pair — and ~95 cards with a double-faced card, non-numeric collector numbers, and a
  card reprinted across two sets sharing one `oracle_id` so the card-detail "other
  printings" view has something to show),
  plus **a year** of daily price history per card so the card-detail chart has real
  movement without a network. For offline dev, CI, and `npm run test:e2e`. It reuses the real
  `map::map_card`/`ingest::import_sets`/`flush_cards`/`put_state` path (so seeded rows are
  shaped exactly like imported ones) and reuses the same `(game, "default_cards")`
  `ingest_state` row, marking it `complete` with a synthetic `source_updated_at`
  (`dummy-seed-v1`) — a later real sync's version gate sees the mismatch and
  re-imports, so dummy mode never locks out real data. It is **upsert-only** (never
  deletes), so toggling it on a DB that already holds real cards leaves a real+dummy
  mix; point it at a fresh/dedicated DB (or `:memory:` in tests). The seeded price
  history is a per-card **seeded random walk** (`StdRng` seeded from the card id,
  anchored so day 0 equals the card's current price): random-looking yet byte-identical
  on a same-day reseed, but because the window ends at "today" and nothing is deleted,
  an on-disk dummy DB rebooted on a *later* calendar day re-stamps the shifted older
  dates and leaves rows past the year mark in place (harmless drift on fabricated data —
  another reason to keep dummy mode on a fresh/dedicated DB). Tests call
  `scryfall::dummy::seed` directly against an in-memory DB rather than booting the
  binary.
- **Secret Lair drop snapshot:** Scryfall breaks the Secret Lair Drop set (`sld`)
  into named "drops" (e.g. "Wild in Bloom") on its gallery page, but those curated
  titles are **not** in the bulk card API we ingest — only the page's
  collector-number groupings carry them. Each card is matched to its drop by
  `(game, set_code, collector_number)` from a **swappable runtime table** (seeded by the
  committed `scryfall/sld_drops.json`, refreshed daily via the mirror scrape/import, and
  persisted + reseeded at boot — see the **Secret Lair drop snapshot — a runtime overlay**
  trade-off below for the full mechanism). The loaded table **goes stale** between
  refreshes: a drop released after it has no title, so its cards surface under a trailing
  `"Other"` group (graceful). Per-card drop membership is **derived live** — the `drop_*`
  fields and `/drops` endpoint read it from the loaded table, not stored as rows (the
  snapshot JSON itself is now persisted in `sld_drop_snapshot` and reseeded at boot). A unit
  test guards that the shipped seed JSON parses and covers `sld`.
- **Secret Lair sale countdown (release calendar):** a drop's `sale` — when the pre-queue
  opens and when the sale starts — is **Wizards' usual schedule, not catalog data**: online
  drops go live at 9:00 a.m. Pacific and the Secret Lair Queue FAQ says the pre-queue is
  "generally available one hour before the sale is live, usually at 8:00am PT" (spots taken
  in it are randomized at the start). Decided **server-side, once**, in
  `catalog::releases::secret_lair_sale_schedule` — beside the release definition (only the
  calendar reads it; the heads-ups don't) — so every client (the SPA, API-key callers) reads
  the same instants; the response stays a pure function of the catalog's card dates (no
  clock), so the CDN/ETag entry is still shared. **Only on a drop's first date:** a drop
  dates its listing by its earliest *in-window* card, so a window that starts after the real
  sale but holds a straggler card would schedule a phantom sale; `sld_drops_releasing` also
  reports `first_released_at` (earliest card up to `to`, no lower bound) and the handler
  gives a `sale` only when the two agree. **`America/Los_Angeles` via `chrono-tz`**, not a fixed UTC−8: the
  sale is 9 a.m. *local* Pacific, 17:00Z in winter and 16:00Z in summer. **Monday-gated, plus
  a curated list of confirmed off-Monday sale days:** Scryfall's `released_at` on `sld` cards
  matched the sale day for every 2026 online drop/superdrop checked, nearly all Mondays; the
  other off-Monday dates (MagicCon Fridays, e.g. 2026-07-17, sold at the event from 10:00
  CEST; the 2026-05-01 "Handsome Humans", the 2026-08-04 Hatsune Miku commander deck, the
  2026-11-13 Extra Life drop) are convention/promo items or one-offs that don't follow the
  pattern, so the function declines (`sale: null`) rather than count down to a wrong instant.
  But Wizards does sometimes run a regular storefront sale off a Monday — the Wednesday
  2026-12-16 Doomsdrop (issue #750: three Marvel drops "arrive in the Secret Lair storefront
  on December 16, 2026") — so `SECRET_LAIR_OFF_MONDAY_SALE_DAYS` admits the dates Wizards' own
  announcement confirms as online storefront sales. *Why a hand-curated date list:* dropping
  the gate would put a confident 9 a.m. PT countdown on every convention item, and nothing in
  the catalog (cards or products) tells a promo apart from an online sale, so it can't be
  inferred either — a wrong countdown is still worse than none. *Why date-keyed:* drop slugs
  come from the runtime-scraped drop table and can shift, while the date is what the function
  already takes; the cost is that another drop first dated the same day shares the schedule.
  A pin test keeps the list sorted, unique and free of Mondays (dead weight). **Unknown is
  said out loud:** a drop listed on its first date whose schedule was declined carries
  `sale_time_unknown: true` (a straggler and a scheduled drop `false`), and the SPA (on an
  upcoming drop) and MCP word it as "sale time not known" — silently omitting the countdown
  read as "no sale" or "no queue", which the catalog doesn't know either. **Never sets:** The Zeta Set (`slz`) sold from Tue 2026-09-01 9 a.m. PT but is
  dated 2026-09-02 — a Secret Lair set's date is not its sale day. **Worded as a convention**
  ("usual", the FAQ's own times shown beside the local ones) because sales have been paused or
  delayed after opening; the countdown also hides at the start instead of claiming stock.
  The SPA shows the countdown **once per sale instant**, heading a framed group of the drops
  that share it (`lib/releases.ts` `monthItems`): a superdrop lists many drops on one sale day,
  and a countdown repeated on every row is noise. The rows carry no clock — the view owns the
  "started" moment (`tenseAt`) and the chips' tense follows it.
  If Wizards moves the hour or the weekday, change the named constants beside the function;
  a newly announced off-Monday storefront sale is one line on the confirmed-days list.
- **Empty months hidden by default (release calendar):** a month with nothing to show — no
  release at all, or none matching `?type=` — is dropped, section and chip, rather than
  rendered as "nothing in the catalog yet": most windows paged back through history are
  mostly gaps, and a column of empty headings buries the releases. The cost is that a gap no
  longer reads as a fact on the page; the navigator's "Hide empty months" toggle says how
  many it is hiding and turns them back on. A **per-viewer display preference** (localStorage,
  `stores/releaseCalendar.ts`), not a URL param: it changes no data, so it stays out of the
  shareable link and out of the calendar request (whose URL is shared CDN-wide).
  `calendarMonths` still returns every month; hiding is `visibleCalendarMonths`, applied last.
- **Release calendar cold reads: one covering index plus two explicit `VACUUM`s, not tuned
  autovacuum.** A year-ish `/releases` window took 1.5–2.5 s on a cold prod cache (0.2–0.35 s
  narrow). Profiled on a local Postgres 16 with the real catalog (111,109 `cards`, 1,402,481
  `sealed_contents`), counting cold shared-buffer page reads (≈ 0.75 ms each in prod), a
  `2025-09-01..2026-03-31` window read **3,497** pages — 2,011 in `sld_drops_releasing`, 816 in
  `drop_products`' `sealed_contents` lookup — and `2022-02-03..2022-12-04` **5,071**. Three causes,
  three fixes, together **551–600** and **1,011** pages:
  - **`m..088`'s `cards (game, set_code, released_at, collector_number, id)`** makes the per-drop
    date read index-only (2,011 → 17). `collector_number` is there because it is the projected
    column — without it every hit is a heap visit, which was the whole cost; the trailing `id`
    lets `drop_products`' by-id lookup (`id IN (…)` selecting `id, collector_number`) go
    index-only too (162 → 3; without it, a bitmap heap scan). A plain btree, not `INCLUDE`/partial,
    so SQLite gets the identical index (and picks it — the migration's planner canary).
  - **`sealed_contents` is re-`VACUUM`ed after the exclusivity stamp** (`maintain_sealed_contents`,
    only when the stamp changed rows). The post-rebuild vacuum sets the visibility map, then the
    same tick's stamp `UPDATE`s 69,443 scattered rows and leaves 2,453 of 20,734 pages
    all-visible; the calendar's index-only lookup paid a heap fetch per row (816 → 23 after the
    re-vacuum).
  - **`cards` is `VACUUM`ed once per tick** (`maintain_cards`, end of `refresh_all`). A simulated
    10% churn left 12,829 of 25,529 pages all-visible and took `sets_with_subtypes`' existing
    index-only scan from 25 to 6,935 page reads.
  Why explicit passes rather than `m..053`-style per-table autovacuum thresholds: the churn
  happens at a **known moment**, inside the sync tick under its leader lock, so a `VACUUM`
  right there is deterministic — one pass per tick (0.44 s for `sealed_contents`, 3.1 s cold
  for `cards`), done before the tick releases the lock — with nothing to keep in step with
  table size; a threshold would have to be re-derived as the tables grow (the stamp's churn
  is ~5%, 69k of 1.4M rows, far under the default 20%) and would still leave the timing to the
  launcher. It is the `maintain_price_history` pattern, minus a threshold backstop: if the
  explicit pass fails, the cost is the heap fetches until the next tick, not a correctness
  problem. This **reverses** the older "`cards` is never `VACUUM`ed" premise that
  `m..034`/`m..044`/`m..076` and the snapshot bullet (§Price history) reason from — their
  "tiny index, robust to a churned VM" choices stand on their own merits and were not
  re-measured.
- **Sealed-product contents (MTGJSON):** the card-detail "which sealed products is this
  card in?" feature (`crate::mtgjson` → `sealed_contents`) is fed from MTGJSON's
  `AllPrintings.json` (MIT-licensed), the only open source that carries sealed-product
  contents *and* the join keys we need (`sealedProduct.identifiers.tcgplayerProductId` →
  `products.external_id`; card `identifiers.scryfallId` → `cards.external_id`). It runs
  in `catalog::refresh_all` after the Scryfall + TCGCSV syncs (so both tables exist to
  resolve against) and is **version-gated on the file's HTTP `ETag`** (`Meta.json` bumps
  daily from price rebuilds, so it's useless as a gate).

  **Derived booster pull-pools (issue #290).** A sealed product's
  shared-pool / family-exclusive split needs a product to carry
  `booster`-membership rows for the boosters it *offers*. MTGJSON's native `sealed` recursion
  gives most bundles their pool (a gift box that lists its play + collector boosters expands
  both), but two gaps remain, filled by **ingest-time synthesis** (`mtgjson::ingest`,
  `merge_contained_booster_pools` + `merge_sibling_booster_pools`), each gated on "the product
  has **no** booster rows of its own" so MTGJSON / the fallback stay authoritative: (a) a
  bundle whose `contents: null` was composed only by the fallback (Avatar's Commander's Bundle)
  inherits the pools of the boosters its **`sealed_components`** link; (b) a booster *variant*
  with no pool — a "Sleeved Play Booster Pack", a language edition — inherits its **canonical
  same-set / same-family sibling's** pool (the fullest one in the group). The sibling rule can
  over-share a genuinely-distinct-but-empty variant (a "Minimal"/"Omega" pack) the standard
  family pool, but it only ever touches products that would otherwise render *nothing*, and a
  variant carrying its own curated pool (a "Sample" pack) is non-empty so it's left alone.
  Because this is **pure code** (no data file), its version is a bumped constant
  (`DERIVATION_VERSION`) folded into the gate, so changing the logic forces one rebuild.
  The **exclusive split** is judged only for a product whose *own* `product_type` is a
  booster family. It used to borrow a bundle's contained premium booster's family (Collector,
  else the generic Chocobo case), but that surfaced an "Exclusive to Collector Boosters"
  section on any bundle whose synthesized or upstream pool rows were direct (unattributed) —
  the very duplication the inherited-section hiding exists to prevent — so a bundle's pool
  now renders whole and the call-out lives only on the wrapped boosters' own pages (issue
  #646 follow-up).

  It was judged **at read time** until it became a measured production cost: the answer is a
  cross-product fact — decided by every *sibling* booster's whole pull pool, not by the row
  it lands on — so it could not be narrowed to the page being served, and the set it produces
  is also a sort key (exclusive printings lead the shared pool), so even page 3 of a card
  list needed all of it. One collector booster's comparison scan measured **7.2 s over 7,968
  rows**, paid on every `/cards` *and* `/cards/sections` request. It now rides a
  `sealed_contents.exclusive` column (`m..085`) stamped by
  `catalog::sealed_exclusives::refresh_sealed_exclusives`. That pass is wired like
  `precon_values`, not like the derivation — **per sync tick, at boot only on the no-sync path,
  never inside the ETag-gated rebuild** — because its two inputs move independently: `sealed_contents` is
  rebuilt on MTGJSON's ETag, but the family judgement reads `products.product_type`, which
  the TCGCSV sweep reclassifies on its own schedule. Folding it at rebuild time would go
  stale on a reclassification and would have needed a `DERIVATION_VERSION` bump (a forced
  re-walk of a 600 MB document) to populate at all; the per-tick pass needs neither. The
  read still intersects the stored flag with the plain view's *collapsed* membership, because
  the column is deliberately blind to it: a card a product both guarantees and can pull
  collapses to `contains`, and a guarantee outranks a pull, so it must not lead the booster
  pool as an exclusive.

  **Booster odds — the weights the walk used to throw away (issue #682).** The membership
  pass reads a set's `booster` map only for the *set* of cards a pack can yield, discarding
  every slot weight, variant and sheet flag; `mtgjson::boosters` walks the same parse tree
  and the same `Indexes` to keep them (two more of `refresh_inner`'s five pure passes — the
  pack links, then the configurations they name), and `mtgjson::ingest::boosters`
  writes them into `booster_configs` / `booster_sheets` / `sealed_packs` in the sealed sync's
  own transaction (so a reader never sees a half-rebuilt table). Decisions, and what they
  cost: **(a) The weights now ride the parse.** `Sheet.cards` went from a list of `uuid`s to
  an ordered list of `(uuid, weight)` — still a `Vec`, never a `HashMap`, for the reason it
  never was one: the document holds on the order of a million sheet entries, so a table's
  per-entry overhead is real money on a sync that has to fit the 1 GB App Platform instance.
  Carrying the `u32` beside each id costs single-digit megabytes there, and the raw booster
  data is dropped the moment `rebuild` has consumed it, before the commit. **(b) Only
  configurations a catalog product actually opens are stored.** Both reads are product-keyed,
  so the pack walk runs *first* and its `(set, code)` pairs are the only configurations built
  — a set's unreferenced boosters would be rows nothing can reach. **(c) Quantities are
  flattened at ingest, not at read time.** `contents.pack` references count once each and a
  `contents.sealed` reference recurses with the running quantity multiplied by its `count`,
  so a booster box becomes one row of quantity 36 and a case of six boxes 216. The cycle
  guard is a **path stack** (entered on the way down, released on the way back up) rather
  than the membership walk's branch-global `visited` set — for a *membership* a second
  reference to the same pack adds nothing, but two sibling references are two real packs and
  must both count — and the product's own `uuid` seeds that stack, so a product referencing
  itself is a cycle like any other. Across *entries*, though, the fold takes the **maximum**,
  not the sum: two `sealedProduct` entries sharing one `tcgplayerProductId` describe the same
  physical product twice, and summing them would sell a 36-pack box as 72. **(d) A weight is
  parsed tolerantly.** A `null` or a negative costs that entry its weight, a float is
  truncated, and a value past `u32::MAX` saturates — rather than any of them costing the
  whole catalog its sync, the same lesson the upstream `download_uri` rename taught (a
  required field in a ~600 MB document parsed all-or-nothing is a single point of failure),
  applied here to a field that occurs a million times.
  **(e) It is derived data, so it is version-gated like the rest:** `DERIVATION_VERSION`
  became `booster-pool-2+precon-2+packs-1`, and any change to how a pack's quantity is
  flattened, a variant kept, or a sheet weighted needs another bump — the sync is otherwise
  ETag-gated, so a pure code change takes effect no other way.

  Trade-offs: (1) `AllPrintings`
  is one ~600 MB document; we stream the ~160 MB gzip straight through decode + parse
  (the compressed body is never resident) and retain only trimmed structs, but a rebuild
  still transiently uses a few hundred MB (the resolved membership set is large — a
  normal set's booster sheets span ~its whole card list) — acceptable for a daily,
  ETag-gated background task; resolving catalog ids before the walk so it emits
  internal-id rows directly is future work to bound that further.
  (2) The `booster` bucket ("can be pulled from") is inherently the whole set, so a
  common card lists ~its set's booster products — honest but low-signal; the UI groups it
  as a distinct "Can be pulled from" section so it doesn't masquerade as a guaranteed
  "Found in". (3) Contents reference cards by MTGJSON `uuid` / `(set, number)`; the ingest
  resolves them via the same file's `cards[]`, so a **cross-set** reference whose card
  isn't in the ref's own set (a rare bonus-sheet / The-List case) can go unresolved and be
  skipped. (4) The table is **rebuilt wholesale** each run (delete-then-insert in one txn),
  so a product whose contents changed never leaves a stale row. The offline dummy seed
  fabricates a handful of memberships so the feature renders without a live pull.
  (5) MTGJSON's contents are hand-curated upstream and **lag** — some products ship with
  `contents: null` (e.g. Avatar's "Commander's Bundle", whose borderless "Eternal"
  Commander-staple reprints — Sol Ring, Deflecting Swat, … — would otherwise show no
  sealed product at all). `mtgjson::fallback` (`fallback_sealed.json`, a committed snapshot
  like `scryfall/sld_drops.json`, keyed by `(set, number)` + membership) fills those gaps,
  merged **per-product only when MTGJSON emitted zero rows for that product** — so MTGJSON
  stays authoritative and a fallback entry self-retires the moment upstream authors the
  product's contents (no code change). The escape hatch is an entry flagged
  `supplement: true` (issue #352): when upstream *does* describe a product but is missing an
  axis — the Commander's Bundle's contents became a `deck` reference that originally
  resolved to no deck data (its guaranteed staples and 2-of-10 pool vanished while the
  product still counted as "described"), and its land packs are textual-only — the entry's
  memberships merge **alongside** upstream's rows instead of stepping aside. Supplements
  are add-only by default: a row upstream later authors dedups away (per-card self-retirement,
  the same pattern as the SLD bonus-pool pass). A narrowly-scoped
  `override_memberships: true` handles the next upstream state: the bundle deck now resolves,
  but MTGJSON's deck shape marks all 13 staples as guaranteed and cannot express that 10 are
  a two-of-ten random pool. For only the curated product/card pairs, contradictory upstream
  memberships are removed before the fallback rows are inserted; unrelated upstream rows
  remain authoritative. In both modes the entry's `components` keep the usual
  only-when-upstream-empty gate — so upstream's composition (e.g. its "1× Commander's Bundle"
  deck line) renders as-is. The file's content hash is folded into the version
  gate alongside the ETag (`ingest::compose_version`), so editing the fallback data rebuilds
  on the next sync even when `AllPrintings.json` is unchanged (which forces one full re-fetch
  to rebuild the merged table — rare, only on a fallback edit). The correct long-term fix for
  a gap is still to author the contents upstream; the fallback is the stopgap until it flows in.
  The authoritative upstream that `AllPrintings.json` is built from is the community repo
  **`mtgjson/mtg-sealed-content`** (raw `.../main/data/{contents,products}/<SET>.yaml`): per set,
  `contents/<SET>.yaml` maps a product name → its `sealed` (child products, `{count, name, set}`)
  / `card` / `deck` / `other` breakdown (an **empty `[]` = unauthored upstream**), and
  `products/<SET>.yaml` maps that name → `identifiers.tcgplayerProductId` — the join key onto our
  `products.external_id`. When hand-authoring a fallback entry, **pull from there rather than
  hand-researching**: our synced `AllPrintings.json` can *lag* this repo, so a `contents: null`
  in our DB may already be authored upstream; if it's empty there too, the gap is genuinely
  unauthored (the Secret Lair superdrop bundles below were, as of #279). (taw's
  `magic-sealed-data` is a *different* repo — booster-pack collation only, no Secret Lair.)
- **Secret Lair tokens count as contents; every other token doesn't:** MTGJSON keeps token
  printings in a set's `tokens[]`, not `cards[]`, and names them from a deck's separate `tokens`
  board (`{uuid, count, isFoil}`) or straight from a product's `contents.card`. The walk used to
  read only the main board + commander and resolve uuids against cards only, so "Secret Lair
  Drop: Featuring: Not a Wolf" listed SLD 1608–1612 but not its Wolf (SLD #1613), and the
  Garfield Lasagna Food token promo (tcgplayer 710672, whose only content is SLD #918) listed
  nothing at all. A Secret Lair token is a numbered printing the product is sold on, with a real
  price — in a drop and in a Secret Lair Commander deck alike (Goblin Storm's Goblin + Storm
  Counter, Raining Cats and Dogs' Dog + Cat, all foil). Everything else that MTGJSON calls a
  token is an accessory: measured against the full `AllPrintings` (2026-11-25 build), 28
  direct `contents.card` refs outside `SLD` name tokens — the AFR/CLB bundles' and prerelease
  packs' dungeons / Initiative, M15's prerelease-kit Wolf, MID's Day // Night, EMN's Zombie —
  and two `SLD` Commander decks ("Odds and Ends", Hatsune Miku) carry generic `VOW`/`STX`/
  `MKC`/`PLST` tokens beside their own. So the line is drawn on the **token printing's set**
  (`sld`), not on the deck's type (that missed the Secret Lair Commander decks) nor on the
  product's set (that would let the generic reprints in). No other Secret Lair set (`SLC`,
  `SLU`, `SLP`, `PSSC`) has a `tokens[]` today, so `sld` alone is the whole family; a new one
  would need adding. The bridge is kept separate from the card bridge and uuid-only so a token
  can't shadow a card and nothing that names cards by `(set, number)` or by sheet uuid starts
  resolving tokens. Versus the first cut, nine `SLD` products gain rows: six Commander decks,
  the Food promo, and "Their Magic is Limitless" (+ Foil), whose Elf Warriors sit in `variable`
  configs and so land as `variable`. The rebuild is forced by `DERIVATION_VERSION`'s
  `contents-1`.
- **Secret Lair drop contents — derived, not hand-authored (`mtgjson::sld`):** MTGJSON ships
  many `SLD` (Secret Lair Drop) products with `contents: null`, but unlike ordinary packaging
  a drop's meaningful contents is the specific *list of cards* in that drop — and the app
  already tracks that (`scryfall::drops` / `sld_drops.json`, a title + collector numbers per
  drop). So instead of hand-typing card lists (which would rot as new drops sync), the ingest
  **derives** them: a null-contents `SLD` product's name (`Secret Lair Drop: <drop> - <Foil|
  Non-Foil> Edition`) is matched to its drop by normalised title, and the drop's cards become
  the product's `contains` contents (foil per the edition). Choices: (1) It's a **third source**
  after MTGJSON and the fallback, under the **same per-product gate** (applied only to products
  with no membership row yet) — so upstream stays authoritative and a derived entry self-retires
  when MTGJSON authors the product. (2) Matching is **exact normalised-title only** (case/
  punctuation-insensitive), which is *safe* (validated at ~99.8% on the drop products MTGJSON
  *does* describe — an unmatched product simply shows nothing, never a *wrong* drop) at the cost
  of recall; a tiny curated `PRODUCT_DROP_OVERRIDES` (TCGplayer id → drop slug) covers the few
  localised drops named differently on the storefront vs Scryfall's gallery. (3) The derivation's
  inputs (the *live* drop snapshot + overrides) are hashed into the ingest **version gate**
  alongside the ETag + fallback hash — computed live, not memoised — so a refreshed drop snapshot
  (the mirror's daily scrape / a consumer's daily import, or regenerating `sld_drops.json`) re-runs
  it on the next sync. See the **Secret Lair drop snapshot** trade-off below for how that snapshot
  is now refreshed at runtime. (4)
  Secret Lair **superdrop bundles** (a bundle *of drops*) are the inverse case: their composition
  isn't derivable from the drop snapshot and MTGJSON leaves it `null`, so it's hand-authored in
  `fallback_sealed.json` as linked `sealed` components (the drops the bundle contains) — the
  usual fallback stopgap, self-retiring when `mtgjson/mtg-sealed-content` authors it upstream.
  (5) **Random bonus cards (`merge_sld_bonus_cards` in `mtgjson::ingest`).** Some Secret Lair
  superdrops ship **one unpredictable bonus card** with every drop, drawn *at random* from a pool,
  *in addition to* the drop's own cards. They're recorded `variable` ("may be included") from a
  curated `RANDOM_BONUS_POOLS` table keyed by `sld_drops.json` slug, with the pool shared across a
  superdrop's drops (e.g. each Avatar drop draws one of Command Tower / Fellwar Stone — *one*, not
  both, so `variable` not `contains`). The key design point: this pass is **not gated on `covered`**
  the way `merge_sld_derived` (the drop's *own* cards) is — the bonus pool is a separate axis, so it
  must attach even once MTGJSON authors the drop's deck and flips the product to "covered"
  (otherwise the bonus would *vanish* exactly when upstream fills in the deck). It stays **add-only
  and self-retires _per card_**: `rows` is a set, so a `(product, card, variable, foil)` MTGJSON
  already authored is deduplicated away — upstream wins for every card it names, while a pool card it
  *omits* still surfaces. (A per-**product** self-retire was rejected: MTGJSON authors only each
  FINAL FANTASY drop's *own* per-drop card `7001`/`7002`/`7003` as `variable`, so skipping the whole
  product would suppress the genuinely-additive shared Evoke pool `7004`–`7008` — the valuable
  chase.)
  **The table is deliberately tiny.** The bulk of SLD bonus pools *are* enumerated by MTGJSON's
  `AllPrintings` `variable` contents (e.g. A Box of Rocks, Brain Dead, the Marvel singles); the
  ingest already surfaces those directly, so duplicating them here would only be maintenance
  surface that self-retires anyway. Only the superdrops MTGJSON does **not** deliver are curated:
  **Avatar** (`7062`/`7063`, marked `other: "Bonus card unknown"`), **Marvel's Spider-Man**
  (`7013`–`7021`, axis omitted), **FINAL FANTASY** (`7004`–`7008`, only the per-drop card authored),
  and **TMNT** (`7077`/`7078`/`7083` Slime Against Humanity, `other: "Bonus card unknown"`). Every
  pool was verified card-for-card against Scryfall's `sld` set (`promo_types` includes `sldbonus`)
  and each drop's published bonus mechanics; a number already in **every** listed drop's own gallery
  is excluded so it can't be shadowed, and a drop absent from the table simply shows no bonus pool —
  never a wrong one. The table is hashed into the derivation version alongside the drop snapshot, so
  editing it re-runs the pass on the next sync.
- **Secret Lair drop snapshot — a runtime overlay, seeded by a committed file (`scryfall::drops`).**
  The curated drop titles aren't in the bulk card API; they live only on Scryfall's `/sets/sld`
  gallery page (and, since (5) below, The Zeta Set's treatment sections only on `/sets/slz`).
  Originally we scraped that page **offline** (`api/scripts/gen-sld-drops.mjs`) and
  committed the result (`scryfall/sld_drops.json`), so the API had no runtime scrape dependency —
  but new drops then needed a human to re-run the script and redeploy. Now the committed file only
  **seeds** the drop store at boot (and is the offline / first-boot fallback), and the store is
  *swapped at runtime*: the **mirror origin** (`MIRROR_ENABLED`) re-scrapes the gallery daily
  (`scryfall::sld_scrape`, the JS scraper ported to Rust) and installs the fresh snapshot, serving
  it at `GET /api/mirror/scryfall/sld-drops`; **every other instance** imports that snapshot from
  the mirror daily (`scryfall::sld_sync`, `SLD_DROPS_IMPORT_ENABLED` on by default) — the same
  "contact one origin, not the upstream" posture as the dataset mirror and the fingerprint index,
  and it honours the self-host-never-scrapes rule (only the origin talks to Scryfall). Choices:
  (1) The store is a **process-global `RwLock<Arc<Tables>>`** (not per-`AppState`), because the read
  path reaches it from a bare `From<card::Model>` conversion with no state in hand; the swap is the
  same brief-lock/clone-an-`Arc` pattern the fingerprint index uses, and `drops::table()` now hands
  out an owned `Arc<DropTable>` so a reader is stable across a concurrent swap. (2) `install_snapshot`
  **validates before swapping** — a snapshot missing the `mtg/sld` set (a markup change that yields
  zero drops) is *rejected*, so a broken scrape/import never wipes the good table; the origin keeps
  serving its last-good (ultimately the committed) snapshot. (3) **The snapshot blob IS persisted** —
  in a dedicated single-row `sld_drop_snapshot` table (`scryfall::sld_persist`; migration m000054),
  and the store is **reseeded from it at boot** before the first-refresh deferral. Without
  persistence the in-memory store reseeds from the committed file each boot, so a restart soon after
  a refresh would serve that stale seed for up to a full interval — the `initial_delay` deferral
  honours the last-run *timestamp*, but the in-memory data was thrown away on restart. Reseeding from
  the last-good persisted snapshot makes that deferral correct: it serves fresh drops, the mirror
  origin serves the same `ETag` it served before the restart, and a consumer's conditional import
  `304`s onto the persisted snapshot rather than the seed. It's its **own** table, not a column on
  `ingest_state`, because the ~58KB blob would otherwise be dragged into every unfiltered
  `ingest_state` read (e.g. the sitemap's global last-modified query), and `StateFields` (no
  `Default`, built at ~9 unrelated call sites) would carry an SLD-only field everywhere. The
  `(mtg, sld_drops)` `ingest_state` row still records the last-run time + import `ETag`, so a restart
  within the interval **defers** the first scrape/import and after a long downtime runs immediately
  (`sld_tasks::initial_delay`); the committed file remains the offline / first-boot fallback (no
  persisted row yet). The stored `content_version` + `updated_at` also make "which drop snapshot is
  loaded, and when did it last refresh" queryable.
  (4) The content version hashes
  the drop **data** (each set's ordered drops), *not* the JSON bytes — so the pretty-printed
  committed seed and the mirror's compact scrape of the *same* drops share a version. The
  whole-snapshot hash is the mirror `ETag` (a `304` when unchanged); the sealed-contents derivation
  version (`sld::derivation_version`, computed live) keys on the **`sld` table's own** hash
  (`DropTable::content_version`, same scheme, that set alone — see (5)). Hashing the raw bytes
  instead would make every reboot (which reseeds from the persisted snapshot, or the committed file
  on first boot) look like a change versus the last-imported compact snapshot and trip a needless
  full `AllPrintings` rebuild; hashing the data means only a *real* `sld` drop change re-derives
  SLD product contents (even when `AllPrintings.json` is byte-identical). The
  mirror endpoint also reads the body + version from a single store snapshot, so a concurrent daily
  swap can't pair a stale `ETag` with a fresh body.
  (5) **The scrape is a list of galleries, and they fail independently.** The Zeta Set (`slz`,
  2026-09) is a Secret Lair release Scryfall filed as its own top-level set, and its gallery groups
  the cards into three print-treatment sections (Photocopy / Photocopy Negatives / Color Banding,
  collector numbers 1–121 / 122–242 / 243–363) that the card data doesn't distinguish — every
  printing is black-bordered, full-art, nonfoil, with no `promo_types` — so `subtypes::classify`
  could only ever file the whole set under "Full Art". The by-treatment view's curated
  `subtype_overrides.json` was the other candidate seam, but it can only name the six existing
  sub-types and has no refresh path; the sections are exactly what the `sld` scrape already
  parses (same `card-grid-header` markup, same collector-number membership), so
  `drops::GALLERY_SETS` became a registry (`sld`, `slz`; the script's `SETS` mirrors the codes)
  and `slz` rides the same snapshot, persist, mirror and reseed path as a second per-set table.
  The SPA's *behaviour* needed nothing — `has_drops` flows from the store, and `groupMode` already
  lets drops win over derived treatments — but its *vocabulary* did: every group label was the
  literal word "drop" ("By drop", "Filter drops by name…", a card's "Drop" row), and a Zeta
  section is a print treatment, not a drop. So the registry carries each set's **noun**
  (`drop` / `treatment`), published as `drop_noun` on `Set`, `CollectionSet` and `Card`, and the
  SPA builds every such label from it (`useSetGrouping.dropNoun`, `CardMetaList`) — server-owned,
  like the format table, rather than a client-side list of which sets are treatment-grouped.
  The per-set failure policy (`sld_scrape::resolve_set`) is deliberate:
  `sld` is *primary* (its failure fails the run, as before — the install guard would reject the
  snapshot anyway), a *secondary* set's failure **keeps its last-good table** — the store's, else
  the committed seed's (`drops::seed_table`, kept readable beside the swapped store precisely so an
  upgraded instance, whose persisted snapshot predates the set, still carries it on the very scrape
  that fails) — rather than omitting it. Omitting was rejected because it flaps: a transient
  fetch error on one gallery would change the snapshot's content version, then change it back
  when the set returned — and until this change that version also gated the sealed-contents
  derivation (`mtgjson::sld::derivation_version`), which reads only `sld`, so the gate now hashes
  the `sld` table's own `DropTable::content_version()`; a Zeta change can't re-walk
  `AllPrintings`. An all-or-nothing run was rejected because a permanent markup change on the
  *secondary* page (Scryfall merging the sections) would freeze `sld`'s refresh behind a daily
  warning; instead a run that carried a set forward says so in its log line and its
  `ingest_state` detail (`Scrape::carried_forward`), so a page that stays broken is visible in
  the bookkeeping. The one remaining stale-forever case — a secondary gallery that never scrapes
  again — keeps serving sections that still describe the cards (collector numbers don't move),
  which is the same graceful-staleness posture the whole overlay takes. A **consumer** shows
  exactly what its mirror serves: an import that lacks a set the seed carries (a mirror on an
  older build) installs as is and that set is flat until the mirror catches up — the seed is the
  offline/first-boot fallback, never merged into an import, so the mirror's `ETag` always
  describes the body it serves. The committed seed
  gained `slz` via the script's new per-set form (`gen-sld-drops.mjs slz`), which re-scrapes only
  the named set and keeps the others' entries verbatim — a full regeneration moves `sld`'s 400
  seeded drops (Scryfall's gallery had 423 by then, newest first) and a few tests pin that seeded
  order. `mtgjson::sld` (product → drop by title) and `release_alerts` (per-drop heads-ups) still
  read **only the `sld` table** on purpose: a Zeta section is a treatment, not a product and not a
  separately-dated release (the set path already sends the Zeta Set's one heads-up).
- **Sealed-product composition / "what's in the box" (MTGJSON):** the same
  `AllPrintings.json` `sealedProduct.contents` that feeds `sealed_contents` also carries the
  product's *packaging* — `sealed` (nested packs/boxes, **with a `count`** and a `uuid` that
  resolves to the sub-product's `tcgplayerProductId`), `deck`, `card` (fixed promos), and
  `other` (physical extras: dice, storage boxes, land packs). The membership pass flattens
  all of this down to the individual *cards*, discarding the structure — so a second pass
  (`model::build_compositions`) keeps it, in a sibling table `sealed_components`, and the
  `/products/{id}/contents` endpoint links the sub-products a box contains. Design choices:
  (1) A **separate table**, not a column on `products`: the composition is a variable-length
  ordered list with per-item links, and the structural data lives *only* in `AllPrintings`
  (which we don't retain), so it must be persisted at ingest like `sealed_contents`.
  (2) The list is **non-recursive** — a product's *direct* components (a bundle's "9× Play
  Booster", a box's "36× pack"), not the packs' cards (those are already the cards section).
  (3) `pack` (a booster *sheet config*, not a purchasable sub-product — and at the top level
  usually a pack describing *itself*) and `variable` are **excluded** from the composition;
  they're left to the card-membership pass, so a bare booster pack shows *no* "what's in the
  box" rather than a redundant "1× itself". (4) Both passes run in one `spawn_blocking` over
  the parsed doc, each building its own cheap `Indexes` (the maps are a few ms over the parse
  tree — the ~600 MB cost is the parse, shared); both tables are wiped+rebuilt in the same
  txn. (5) `mtgjson::fallback` gained a `components` list (same per-product gate: applied only
  when MTGJSON gave that product *no* composition) so the `contents: null` products get a
  hand-authored box — e.g. the Avatar Commander's Bundle's "9× Play Booster + 1× Collector
  Booster + lands + life counter + storage box", the retail manifest MTGJSON hasn't authored.
  (6) The `/products/{id}/containers` endpoint reads the same table in reverse by
  `child_product_id`, letting a booster pack show the boxes and bundles that directly contain
  it (issue #415). This remains non-recursive and data-backed — it does not guess relationships
  from names — and repeated child lines in one parent are collapsed with summed quantities.
  A sibling `(game, child_product_id)` index covers this reverse read; the original
  `(game, product_id, position)` unique index continues to cover the forward composition.
- **Gotcha — `reqwest`:** pinned `default-features = false, features = ["rustls",
  "gzip", "stream", "json"]` to use rustls (matching SeaORM's `runtime-tokio-rustls`)
  and to stream + auto-decompress the gzip bulk file. No overall request timeout on
  the client (the bulk download streams for a while); a `read_timeout` guards stalls.

## Booster EV & pack opener (issue #682)

Two public reads over the booster sheet/slot tables the sealed sync now keeps:
`GET …/products/{id}/ev` (what an average copy is worth at today's prices) and
`GET …/products/{id}/open?seed&copies` (one seeded simulation of opening it). Handlers in
`api/src/handlers/catalog/boosters/`, wire shapes in `docs/api-contracts.md`. The
interesting decisions are the ones *not* taken:

- **A normalised `booster_sheet_cards` table — rejected.** A sheet's cards ride a JSON
  `[[card_id, weight], …]` column on the sheet row instead. Normalised, MTG's stored
  configurations would be on the order of a million rows that **nothing queries by card**:
  both reads are product-keyed and always want a whole sheet, so every query would be
  "give me these sheets' rows" — which is exactly what one column already is. Precedent:
  `cards.token_parts` and the `sld_drop_snapshot` singleton. The cost is that a future
  per-*card* read ("which packs can pull this, at what odds?") can't index into it; it
  would scan the card's set's configurations — a dozen rows — which is cheap enough that
  it doesn't justify the other million.
- **Exact without-replacement odds in the EV — rejected.** Each pick is treated as an
  independent weighted draw from its sheet, even where the real sheet is drawn without
  replacement. On a sheet of any real size the difference is invisible; on a tiny one it
  isn't, so rather than model it, **every response that has such a sheet says so** in its
  caveats. The *opener* is the opposite call: it deals actual cards, where the same
  printing twice in one slot would be a visible lie, so it genuinely draws without
  replacement unless upstream marked the sheet `allowDuplicates`.
- **Simulating upstream's colour balancing — rejected.** MTGJSON records that a common
  sheet is colour-balanced (`balanceColors`) but not *how*: the algorithm isn't in the
  data. So the flag is stored, neither read pretends to it, and every response that touches
  such a sheet carries "Colour balancing of common slots isn't simulated." Recorded, not
  simulated — the same stance `token_parts` takes on what a card makes.
- **Re-normalising over the cards we hold — rejected.** A sheet's `total_weight` is
  upstream's, counted **before** dropping the cards our catalog couldn't resolve, and the
  probabilities divide by that. Re-normalising over what survived would silently inflate
  every remaining card's odds — the failure mode where missing data makes the answer look
  *better*. Instead the gap is reported: `priced_share` counts it against the sheet exactly
  as an unpriced card counts, and a caveat names the worst sheets with the share of their
  weight it can't account for (worst first, three named, the rest counted). The read
  applies the same rule to a card whose row vanished *after* the sync wrote the sheet. The
  one asymmetry is the opener's: it cannot deal a card it doesn't have, so its draw runs
  over the stored weights — the single place a simulated pack differs from a real one, and
  the same caveat says so wherever it applies. (Related: a **foil** sheet prices at the card's foil price and
  never falls back to the regular one. An unpriced foil is unpriced; quoting the non-foil
  price there would be a different card's price.)
- **Storing openings server-side — rejected.** No session table, no expiry, nothing to
  clean up: an opening is a pure function of `(product, seed, copies)` and all three ride
  in the URL, exactly like the deck goldfish, so a surprising box is shareable as a link
  and replayable forever. Three consequences are load-bearing. (1) A **seedless** request
  mints a random seed, which makes the response not a function of its URL — and this route
  sits in the public catalog cache group (`s-maxage=3600` plus a day of
  `stale-while-revalidate`), where a shared cache would pin one anonymous visitor's box as
  *the* box for the best part of a day. So it answers `no-store`, the goldfish's rule and
  the goldfish's reason; with a seed it is ordinary cacheable catalog. (2) The generator is
  a **shared seam** (`handlers/shared/rng.rs`), extracted from the goldfish verbatim rather
  than copied: a seed is a wire contract, `rand`'s generators explicitly do not promise a
  stable stream across versions, and a second copy of SplitMix64 could drift from the first
  — so there is one, with a test pinning the reference stream (every shared hand and every
  shared opening ever minted depends on those exact constants). (3) Each pack derives its
  own state from `(seed, its ordinal in the whole opening)` instead of walking one stream
  pack after pack, which makes an opening **prefix-stable across `copies`**: pack *n* is
  the same pack whether you asked for one copy or six, so raising the count extends the run
  rather than rerolling it, and `?pack=&copies=` in a shared URL means one thing.
- **An expected value for a `variable` pack — rejected; it is `null`.**
  `contents.variable` is upstream's "one of these, at random", so averaging over a
  configuration the buyer may not receive would be inventing a number. The pack walk
  doesn't follow `variable` at all, so such a product simply has no `sealed_packs` row and
  both reads treat it as having no booster data — as they do a product MTGJSON doesn't
  describe, or one that opens nothing. `/ev` answers `{ "data": null }` rather than a
  `404`: nothing to say is not a failure, and an error banner on every commander deck in
  the catalog is a worse outcome than a hidden panel. `/open` answers `422`, because there
  the caller asked for something that can't be done.
- **Two bounds, because the pack count alone isn't one.** An opening is capped at 36 packs
  (`MAX_PACKS_PER_OPENING`) — one sealed booster box, so the biggest thing anyone actually
  opens fits exactly, while a case of six boxes doesn't, on purpose: 216 packs is a
  payload, not a read. But a pack's *size* is ingested data too — a variant's slot counts
  and a product's `quantity` both come from upstream — so `MAX_CARDS_PER_OPENING` (1200) is
  checked separately, computed off each pack's fattest variant **before** anything is
  drawn. Both refuse with a `422`; neither can be turned into an unbounded response by a
  query string.
- **The read loads cards twice, deliberately.** A product opening play *and* collector
  boosters names a couple of thousand distinct cards across its sheets, and a `cards` row
  is ~70 columns — but the wire carries a few dozen (`top` lists capped at 3 per slot, 10
  per pack, 12 per copy; an opening bounded at 1200 cards and usually far fewer once the
  duplicates a box deals fold together). So the first pass selects only
  `(id, price_usd, price_usd_foil)` for every sheet card and parses each to cents once
  (a card sits on several sheets and is read once per slot, so parsing per lookup was the
  hot loop), the engines compute on prices alone and *name* the ids they will quote, and
  the second pass fetches whole rows for exactly those. Both are chunked at 900 ids under
  the SQLite bind limit, and a card whose row vanished between the two passes simply drops
  its line — the tolerance every catalog card link takes.

## Price history & the historic-price chart

- **No Postgres timeseries extension — plain relational tables, by design (issue #297).**
  The card- and sealed-product price charts (`GET …/cards/{id}/prices`,
  `…/products/{id}/prices`) are served from two ordinary tables — `card_price_history`
  and `product_price_history` — **not** from any PostgreSQL timeseries extension. There is
  no TimescaleDB, hypertable, `time_bucket`, or continuous aggregate anywhere (a keyword
  sweep across `api/`, `deploy/`, and CI is clean; the *only* Postgres extension the app
  uses is `pg_trgm` for card-name search — m027 — which is not a timeseries one). The
  "timeseries" behaviour lives in a schema shape plus a little app code instead:
  - **Shape.** One row per `(game, entity, day)` of decimal-string prices (kept as the
    provider's strings, never `f64`); `as_of_date` is a zero-padded `"YYYY-MM-DD"` **text**
    column, not a native `DATE` (mirroring `cards.released_at`). The single index on each
    table is the **unique composite** `(game, {card,product}_id, as_of_date)`
    (`idx_card_price_history_game_card_date` / `idx_product_price_history_game_product_date`),
    which doubles as the daily snapshot's upsert key — so it costs nothing extra on write.
  - **The read is a single index range scan, not a scan + sort.** Each endpoint
    (`handlers::catalog::prices::card_prices`, `products::product_prices`) filters
    `game = ? AND id = ?` plus an optional `as_of_date >= cutoff`, ordered by
    `as_of_date ASC`. That composite index is a leading-prefix match: the two equality
    columns seek to one entity's rows, the date cutoff is a range bound on the trailing
    column, and the index's own order **satisfies the `ORDER BY` with no separate sort**
    (lexical order over the zero-padded date string equals chronological order). Confirmed
    on Postgres against a 200k-row stand-in — both the full-history and the windowed query
    plan to `Index Scan … Index Cond: (game, id[, as_of_date >= …])` with **no Sort node**
    and a few hundred buffer hits, sub-millisecond — exactly the shape the weak prod
    Postgres wants, and the same access pattern on SQLite.
  - **Downsampling is app-side, not a DB rollup.** Longer `?range` windows are thinned to
    one representative row per bucket by `handlers::shared::pricing::downsample_rows`
    (keep the *last* real row per `bucket_days`-wide bucket — never averaged, so every
    returned point is a genuine snapshot), so the wire payload and plotted line stay light
    however much history accrues. The DB just returns the windowed, ordered run; the result
    set per request is bounded by one entity's days of captured history (≈ one row/day since
    the 2024-02-08 backfill floor — a few hundred rows), small enough that an in-process
    rollup beats the round-trips a DB-side `GROUP BY` / `time_bucket` would add.
  - **Why not an extension.** The blocker is the runtime dual-backend (SQLite by default,
    Postgres by `DATABASE_URL` scheme, both drivers compiled in; the whole non-search layer
    is portable SeaORM query-builder kept byte-identical on SQLite, and the default tests +
    CI run on SQLite — see "Postgres dual-backend"). A Postgres-only hypertable /
    `time_bucket` / continuous aggregate has no SQLite equivalent, so it can't be *shared*:
    adopting one means either dropping SQLite or carrying a second, divergent Postgres-only
    storage/query path behind the `db::Dialect` seam — not worth it for a workload this
    small and point-shaped that is already an O(log n) index range scan. If a single series
    ever did grow huge, the move is Postgres-only *physical* tuning behind that same seam
    (a native `DATE` column + BRIN, or partitioning), never an extension the SQLite default
    can't load.
- **The movers reference-date lookup gets its own descending-latest index (`m…050`).** Both
  price-history twins carry a *second* purpose-built index — `(game, as_of_date, {card,product}_id)`,
  the mirror of `m…031`'s covering index with the key columns reordered. The collection *movers*
  endpoint (`handlers::collection::price_movements`) anchors every window to `SELECT MAX(as_of_date)
  WHERE game = ? AND {card,product}_id IN (…owned…)`; against the `(game, id, as_of_date)` key that
  `MAX` cannot stop early — it reads *every* owned item's whole history (on a 17.8M-row Postgres 16
  repro: ~846k entries, planned as a ~176k-cold-heap-read bitmap scan — the shape that logged ~5 s on
  prod — or, VM-warm, a full index-only scan). Leading with `as_of_date` turns it into a **backward
  index-only scan that stops at the first owned row** (measured: 30 entries, 6 buffers, ~2 ms), with
  the trailing id making the `IN (…)` test index-only. Crucially it stays robust to the churned
  visibility map the snapshot leaves behind — the tail seek pays ~30 heap-visibility fetches, not
  176k — so it is the *tiny-point-seek* shape the covering-index audit endorsed, **not** the
  full-table index-only scan it rejected below. It rides the same accepted trade-off as `m…031`
  (another never-pruned index) with negligible write cost: `as_of_date` increases monotonically, so
  each day's rows append at the B-tree's right edge. Of the other three logged statements, the
  windowed value-history fetch is a heap-free index-only scan on `m…031`'s covering index whose
  cold cost is inherent `O(cards × days-in-range)` volume — **but only while the visibility map is
  warm and the planner's stats are fresh**; on the *un-vacuumed, never-`ANALYZE`d* prod table it
  degrades badly (a plan flip and heap-fetch cliff, both fixed by the per-tick maintenance two
  bullets down — read that before trusting "index-only" here). These routes also sit behind the
  analytics response-cache and the `analytics` per-user rate-limit bucket. The remaining two
  (movers' per-item anchor read and value-history's pre-cutoff seed) stopped being whole-history
  scans entirely — next bullet.
- **The per-item anchor reads are correlated `LIMIT 1` point seeks, not grouped aggregates
  (2026-07 slow-log follow-up to `m…050`).** The movers anchor read and value-history's
  pre-cutoff seed used to be grouped aggregates: ten
  `MAX/MIN(CASE WHEN … THEN date||'|'||price… END) … GROUP BY id` string-concat aggregates
  evaluated over *every* captured row of *every* held item (~846k rows × 10 expressions for the
  951-card prod collection). That shape is index-only on `m…031`, but its cost is the volume
  itself — it logged 14.7–19 s cold (~1.2 s warm, CPU-bound in the per-row concat aggregates)
  on prod. `SnapshotSeek` (`handlers::collection::price_movements`) replaces it: the query
  drives from the holdings table (`collection_items` / `collection_product_items` filtered by
  user + game, so the giant `IN (…)` id lists are gone too) and each anchor is a correlated
  scalar sub-select — `game = ? AND id = <holding>.id [AND as_of_date <= target] ORDER BY
  as_of_date DESC LIMIT 1` — one tiny descent of `m…031` per item per anchor, the same
  endorsed tiny-point-seek shape as `m…050`, robust to the churned post-capture visibility
  map. Measured on a faithful 2.7M-row repro (951 held cards × ~900 days), Postgres 16: movers
  anchors 1268 ms → 130 ms warm, ~6.3 s → 0.13 s cold; value-history's cutoff seed
  363 ms → 13 ms; SQLite 1243 ms → 39 ms — byte-identical results, zero heap fetches, no new
  index. Honest caveats: the two `first_priced` anchors filter on a non-key column, so a
  never-priced finish walks that one item's run finding nothing (per-item and aggregate-free,
  but not a true point seek); and product seeks ride `m…020`'s non-covering unique index (one
  heap fetch per returned row — fine at sealed-product counts). Movers additionally accepts an
  optional `?window=<day|week|month|year|two_year|three_year|all_time>` (the biggest-movers
  query-efficiency follow-up): the SPA passes the active window so a visitor who never leaves
  the default computes ~two anchors per held item instead of ten and never pays the all-time
  `first_priced` walk unless "All" is opened — the unrequested anchors are selected as SQL
  `NULL` (`AnchorNeeds`, so their sub-selects are never evaluated) and the ranker skips those
  windows. Both holding kinds still ship for the requested window (so the Singles/Sealed switch
  stays a client-side toggle), the reference dates are computed regardless, and omitting the
  param preserves the original all-windows response for API-key consumers; each window caches
  independently under the same version keys. The windowed raw fetch is deliberately unchanged. The analytics response-cache is also **single-flight** now
  (`AnalyticsCache::get_or_compute`): concurrent misses for one body key compute once — prod
  logged the same movers computation running twice concurrently after a capture orphaned every
  key. The in-flight map is process-local and cancellation-safe (an RAII guard removes the
  entry when a disconnected leader's request future is dropped, waking followers to retry
  leadership), and the leader publishes the body to followers over the watch channel so they
  get it even when the Redis write fails.
- **Those anchor queries run split by item id, a few ranges at a time (2027-01 slow-log
  follow-up).** Each seek is tiny, but one statement runs them strictly one after another: on a
  cold cache every held item waits for its own random index-leaf read. Opening the collection
  page fires three such reads at once (movers, value change, value history's pre-cutoff seed),
  and for a 1,305-card collection prod logged each at ~2.5 s (the
  local repro below reads ~2,300 blocks for one such query).
  `AnchorSeeks` (`handlers::collection::anchor_seeks`) runs the same query once per contiguous
  range of held ids (~150 items a range, at most 32 ranges), up to four at once per read, and
  concatenates the rows in range order. One semaphore in `AppState`, half the DB pool, bounds
  every anchor query in the process, so cold collections can't take the pool from the rest of
  the API. The three reads start a third of the way round from each other, because over the same
  cards in the same order they would wait on the same blocks. A small holding set, or a pool
  whose half is one connection (SQLite always), runs the original single query.
  **Measured locally, not in production:** Postgres 16, 111k cards × 200 days (22.2M rows), a
  1,305-card collection, 128 MB `shared_buffers`, the OS cache dropped before each run, 10 pooled
  connections, medians of 3 runs, the SQL replayed by a script rather than the app; each query
  read the latest and week anchors, split as 9 ranges, 4 streams per read, 5 shared permits:

  | | Single query | Split |
  |---|---|---|
  | Three reads at once, 1 ms added per block read | 3.18 s | 0.72 s (1.01 s without the staggered start) |
  | One read alone, 1 ms added per block read | 3.19 s | 1.00 s |
  | Three reads at once, raw fast local disk | 0.21 s | 0.09 s |
  | One read alone, raw fast local disk | 0.18 s | 0.07 s |

  The added 1 ms is a guess at prod's disk: its ~2.5 s spread over the repro's ~2,300 reads. The gain in production itself has
  not been measured; it depends on how well that disk serves parallel reads.
  Rejected: a covering `(game, as_of_date, card_id)` index that would put a day's prices side by
  side, because the prod disk has little room for another index on the largest table; and reading
  whole-day slices as the market trends do, because value history needs every day for each held
  card, which a slice per day doesn't serve. `fetch_bucketed_snapshots` and the daily chunked
  fetch are not split: the seed has already warmed the same leaf pages for the daily one.
- **The daily snapshot's cards read is left as a sequential scan — a covering index was measured
  and rejected.** Each tick, `scryfall::price_history::load_price_columns` reads *every* card's
  five price columns (`SELECT id, price_usd, price_usd_foil, price_usd_etched, price_eur, price_tix
  FROM cards WHERE game = ?`, ~106k rows) to snapshot them into history. It shows up as a ~3.7 s slow-query on the
  weak, cold prod Postgres because `game = ?` matches the whole (single-game) table so the planner
  sequential-scans the wide ~140 MB `cards` heap for six tiny columns. The obvious fix — a
  covering index `(game) INCLUDE (id, price_usd, price_usd_foil, price_usd_etched, price_eur, price_tix)` for a
  heap-free index-only scan (the `m…031` `card_price_history` pattern) — was built and benchmarked
  and **deliberately not shipped**: it repeats the `m…033 → m…034` mistake. The snapshot runs in
  the **same sync tick, immediately after** `catalog::refresh_all`'s `flush_cards` rewrites every
  card whose price moved, and `cards` was **never `VACUUM`ed** (m…034's stated invariant — since
  reversed: `refresh_all` now ends with `maintain_cards`, *before* the snapshot; this rejection was
  not re-measured against that, see §Data ingest "Release calendar cold reads"). On a real
  import day **~34 %** of the ~106k cards change price (measured day-over-day from
  `card_price_history`), which — at ~6 rows/heap-page — clears the all-visible bit on ~87 % of
  pages. The index-only scan then either degrades to a per-tuple heap fetch (measured on a faithful
  106,520-row Postgres 17 repro: ~69k heap fetches + random I/O + hint-bit write-back, **slower in
  wall-time than the plain seq scan** despite fewer raw buffers) or the planner reverts to the seq
  scan for no gain — while the `INCLUDE` payload still adds unconditional non-HOT write
  amplification on every price move. The index-only win (~29× fewer buffers) only materialises
  against a well-vacuumed visibility map, precisely the state that does *not* hold when the
  snapshot runs. So the seq scan stays: the read touches the whole partition regardless, and no
  visibility-map-robust index beats it here. (Contrast the foil-enrichment fix in the same audit —
  `m…044`, §Collection import & sync — which *is* shipped because it leans on a tiny partial index
  + point seeks, not a full-table index-only scan, so it is robust to the churned VM.)
- **The value-history read's real cold cost was the un-maintained table, not a missing index — the
  fix is per-tick `VACUUM (ANALYZE)`, plus a wide-range skip-seek (2026-07 slow-log follow-up).**
  The bullets above call the windowed value-history fetch a "heap-free index-only scan whose cost
  is inherent volume." Re-profiling on a faithful 18M-row Postgres 16 repro (20k cards × ~900 days,
  a 956-card collection, cold cache) showed that is true *only when the table is well-maintained* —
  and prod's price-history tables are neither `VACUUM`ed nor `ANALYZE`d, because the daily capture
  inserts one row per entity into a multi-million-row table and Postgres's default *scale-factor*
  autovacuum triggers (`analyze_scale_factor` 0.1, `vacuum_insert_scale_factor` 0.2) only fire after
  ~0.1–0.2·N changes — **months** on a table that large. Two degradations follow, both matching the
  logged ~6 s:
  - **Stale stats flip the plan.** With stats frozen from when the table was far smaller, the
    planner mis-costs `card_id IN (…owned…)` and demotes it from a per-card index seek to an
    in-memory **Filter**, scanning the *whole game's* date window: the 30-day read scanned 620k
    index entries (`Rows Removed by Filter: 590364`, 137,979 buffers) to return 30k rows — **6.7 s**,
    versus **0.16 s** the moment `ANALYZE` ran.
  - **A stale visibility map** turns the covering index's index-only scan into per-row
    heap-visibility fetches: the same read paid ~30k–59k heap fetches (~15× the buffer touches) on a
    churned tail until a `VACUUM` reset the all-visible bits.
  Both are fixed at the source by `catalog::maintain_price_history` — a `VACUUM (ANALYZE)` of both
  price-history tables **right after each capture** (`snapshot_all`), Postgres-only, under the sync
  leader lock, `SHARE UPDATE EXCLUSIVE` so it never blocks traffic, and scanning only the freshly
  appended tail (`as_of_date` is monotonic). `m…053` is the standing backstop: it switches the two
  tables to *absolute* autovacuum thresholds (scale-factor 0) so stats/VM stay fresh even if the
  explicit pass is disabled (`SYNC_INTERVAL_HOURS=0`) or fails. This is deliberately **not** another
  index — the read was already index-only; the table was just never maintained. (`cards` stays the
  documented exception — the bullet above measured a covering index there as a net loss, and `cards`
  is not on this per-capture `VACUUM` path; its own once-per-tick pass is `maintain_cards`.)
- **Wide ranges (`1y`/`2y`/`3y`/`all`) fetch one row per bucket, not every daily row
  (`value_history`).** The daily fetch pulls `O(cards × days-in-range)` rows and thins them in Rust
  (`downsample_rows`); for the wide, downsampled ranges that is up to ~1M rows fetched to plot a few
  dozen points. Naively pushing the thinning into the DB (`DISTINCT ON`/`GROUP BY`) is a **trap** —
  it still scans every daily entry *and* adds a full-set disk sort (measured **slower**: 2.76 s vs
  1.50 s on the all-history read). Instead, for `bucket_days > 1` the fetch runs one correlated
  `LIMIT 1` seek per `(item, downsample bucket)` on the covering index — the [`SnapshotSeek`] shape,
  but a *range* per bucket — so it returns the already-thinned set (all-history: **15k rows vs 861k**,
  at *fewer* cold reads: 8.3k vs 8.6k), which the existing fold + final `downsample_rows` reduce to a
  byte-identical series (a SQLite equivalence test pins this across every wide range). The buckets
  align to `downsample_rows`' `days-since-CE / bucket_days` grid; the pre-cutoff seed still carries a
  real value into the window's first day; `all` reads its start from a cheap `MIN(as_of_date)` on
  `m…050`. The daily ranges (`7d`/`30d`/full) keep the chunked bulk fetch — at daily resolution
  there is nothing to thin, and the covering index already serves them index-only once the table is
  maintained (previous bullet). Cross-backend raw SQL through the `db::Dialect` placeholder seam
  (portable `SELECT … UNION ALL` bucket table; `||`/`COALESCE` like `encoded_snapshot`).

## Commander landscape

- **The eligibility predicate runs in Rust, so the scan reads candidate rows.** "Can be a
  commander" is `rules::can_lead` over `CardFacts` (reminder text stripped, faces fallen back
  to, a P/T box read off the row) — not something one SQL expression can restate without
  forking it. So the endpoint reads the listed printings a sound `LIKE` prefilter lets through
  (tens of thousands of wide rows for Magic, keyset-paged and cut to compact rows as they
  arrive) and judges each in Rust, once per epoch. The alternative — a stored
  `can_be_commander` column stamped at ingest — would be cheaper per read but is a migration
  plus an ingest coupling for a page computed hourly at most; revisit if the scan ever shows up.
- **The scan spells its game filter unindexable on SQLite.** Paging a whole game by `id`
  with `game = ?` indexable plans, on SQLite without statistics, as the `(game, …)` index plus
  a temp B-tree per page (pages × N work); `+cards.game = ?` (through `db::Dialect`, Postgres
  keeps the plain equality) turns it into a rowid range walk — measured about 4× faster over
  the loop. Kept as keyset pages rather than one pass so neither a statement nor a held
  connection spans the whole game. The trends card-meta scan pages the same way and likely has
  the same plan; left alone here (not this feature's seam).
- **The price epoch, not a catalog epoch.** Nothing here is a price, but the price epoch is the
  one invalidation signal that already moves when the sync tick (card sync + combo import)
  finishes; the backfill and foil enrichment also bump it, costing a few needless recomputes.
  A dedicated "catalog epoch" would need every catalog writer to bump it — a new coupling for
  no visible gain, with `BODY_TTL` bounding staleness either way.
- **Legal-only counts, with the excluded said aloud.** Counting every card the rules shape
  accepts would include tokens, Alchemy rebalances and art cards (a legendary creature token is
  "legendary creature"), and banned cards can't lead a real game. The headline is therefore
  Commander-legal cards; the banned / not-legal / unknown-legality counts ride the response and
  the page so nothing disappears silently.
- **Dropped:** a cumulative "commanders that existed in year Y" per identity is derivable
  client-side from `by_year` (the sparklines do it) and isn't sent; per-commander combo counts
  and "commanders by EDHREC rank across all identities" were left out — the former is the
  deck combos read's job, the latter would need more than the five per identity the body
  carries to be correct (an identity's sixth can outrank another's first). Spellbook bracket
  tags beyond `C`/`R` are shown as their code: this app names only what its combo panels
  already name.

## Market trends

- **Two date slices instead of per-item point seeks.** The collection movers point-seek each
  *held* item's anchors (a correlated `LIMIT 1` per item per anchor — §Price history), which is
  right for a few hundred holdings and wrong for the whole catalog: ~100k printings × 2 anchors
  is 200k correlated sub-selects. Catalog-wide, every item shares the same two anchors, so the
  read becomes two contiguous ranges of `m…050`'s `(game, as_of_date, id)` index — one per date,
  in id order, merge-joined in Rust. That is `O(rows on two days)`, independent of how many
  years of history the table holds. The trade-off is that an item is compared only when it was
  **captured on both dates** — a printing missing from the baseline day (added later, or a
  day the capture skipped it) is not a mover, where the collection's carry-forward would have
  used its last earlier price. For a daily feed that is the right reading of "moved this
  window", and it keeps one baseline date per series to report. `m…050` is not covering
  (prices stay on the heap), so each slice pays a heap fetch per row on Postgres. Measured on
  the synthetic Magic-scale database below (`EXPLAIN (ANALYZE, BUFFERS)`, Postgres 16): a
  20,000-row keyset page is an `Index Scan using idx_card_price_history_game_date_card` with
  `Index Cond` on all three columns, ~300 buffers and ~7 ms; the date seeks are a backward
  `Index Only Scan` touching 5 buffers; SQLite's `EXPLAIN QUERY PLAN` shows the same index
  (`SEARCH … USING INDEX idx_card_price_history_game_date_card (game=? AND as_of_date=? AND
  card_id>?)`). That buffer count reflects a day appended contiguously in id order, as the
  capture writes it; on a long-lived table where same-day re-captures rewrite changed rows
  (new heap tuples elsewhere) a slice touches more pages — not measured against prod. No new
  index was added for it; if the cold slice read ever shows in the slow log, an
  `INCLUDE (price_usd, price_usd_foil)` on `m…050` (Postgres) is the measured-first option.
- **Lazily on first read, not in the sync tick.** The tick (`catalog::refresh_all`) takes only
  a `&DatabaseConnection` — no `AppState`, so no memo to fill — and precomputing six windows
  each tick would pay for windows nobody opens. Instead the first read after an epoch bump
  computes its window, behind a per-game gate so a cold burst computes once and at most one
  window's read runs per game at a time; the public catalog CDN group then shields the origin
  for the hour. Every `min_price` floor comes out of the same pass (the percent
  lists are cheap bounded top-N accumulators), so the floor is a pick, not a recompute.
- **The latest date is a completed-capture stamp, not `MAX(as_of_date)`.** The capture upserts
  a day in autocommitted 2000-row batches, so for the minutes the first capture of a new day
  runs, the newest date holds only some entities' rows: comparing it would have ranked a
  half-day as "the market" (every entity not yet captured silently dropped), memoised that
  until the tick's epoch bump and let the CDN keep it for its max-age. Wrapping the capture in
  one transaction was the alternative; a stamp was chosen because it needs no change to the
  writer's batching (a ~100k-row write transaction would hold SQLite's single writer for the
  whole capture and grow its WAL), it also covers a capture that dies half-way (no stamp, so
  the previous whole day stays the latest until a later capture finishes), and it lives in the
  database, so every replica reads the same answer. Bumping the price epoch right after the
  pre-refresh capture was considered and not done: it doesn't stop a mid-capture read (the
  partial day exists before any bump) and it would orphan every user's analytics bodies a
  second time per tick. The stamp is monotonic and written only by the live capture: the
  TCGCSV backfill writes past days in one transaction each, and the dummy seeder writes none,
  so a database with no stamp falls back to the raw `MAX` — on an upgraded deployment that is
  the window until its first capture after the deploy finishes.
- **Keyed on the price epoch, not the latest date.** The snapshot re-runs every tick (an
  intra-day re-capture rewrites today's rows), so the stamped date alone can't say the data
  moved; the analytics price epoch, bumped after every tick, can. A body computed after a new
  day's capture is stamped but before the tick's bump compares the complete new day; one
  computed before compares the complete previous day — either is whole, and the bump at the
  tick's end turns it over.
- **One reference per game per epoch, and the TTL kept.** Every window of a game compares
  against the same latest slice, so `trends/reference.rs` reads it (and the `catalog_cards`
  metadata, release dates included) once per epoch and every later window reads only its
  baseline — about 4.2 MB held per game for Magic (20 bytes per slice row, 16 per listed
  printing, 8 per dated product), dropped when the epoch moves. The `BODY_TTL` age-out was reconsidered and kept as a backstop rather than only for a
  degraded epoch: the in-memory analytics backend's epoch moves only on the process that ran
  the pass (a follower of a Redis-less multi-instance deploy never sees a bump), a failed Redis
  bump is only logged, and the backfill and foil enrichment move prices without a capture
  stamp. With the shared reference, the hourly recompute that costs a single instance is one
  reference read plus a baseline slice per window someone opens (figures below).
- **Measured at Magic scale** (a throwaway benchmark, not committed: the app's own migrations,
  then 110,000 cards across 900 sets and 10,000 products, each with a history row on 242 dates
  — 90 consecutive days plus every 7th day back to 3.15 years, enough for every window — i.e.
  26.6M `card_price_history` + 2.4M `product_price_history` rows written in `(date, id)` order
  like the capture, indexes built after the load; release builds on a 4-core VM, OS page cache
  warm, Postgres 16 with `shared_buffers=1GB`, the request timed with `curl` against a fresh
  process, peak RSS from `VmHWM` reset after boot; two runs each, both shown). Before is the
  first version of this endpoint (10 per list, every window reading its own latest slice and
  metadata, 40-byte slice rows); after is this one (25 per list, the shared reference, 20-byte
  rows). Cold first window: SQLite 0.76 / 0.90 s → 0.70 / 0.65 s; Postgres 0.35 / 0.27 s →
  0.33 / 0.32 s (the first window still reads the latest slice and metadata — unchanged, and
  within run-to-run noise). Each further cold window: SQLite 0.52–0.90 s → 0.20–0.29 s;
  Postgres 0.24–0.36 s → 0.10–0.15 s. All six windows cold, summed: SQLite 3.80 / 4.99 s →
  1.93 / 1.74 s; Postgres 2.05 / 1.53 s → 0.89 / 0.98 s. Peak RSS growth over the process's
  post-boot RSS after the first window: SQLite +33 / +29 MB → +26 / +28 MB, Postgres +30 /
  +25 MB → +17 / +18 MB; after all six: SQLite +49 / +60 MB → +34 / +35 MB, Postgres +56 /
  +55 MB → +28 / +31 MB (allocator high-water marks, not live data). A memoised (warm)
  request answers in 0.4–0.8 ms on either backend, before and after. The uncompressed body
  grew from ~47 KB to ~107 KB with the longer lists (each row carries a full card/product
  payload).
- **Two finish rules on purpose.** Movers take the finish that moved most (so a foil spike
  surfaces, as in the collection movers); aggregates take a fixed primary finish (regular, else
  foil) so the market index and the breadth aren't biased toward whichever finish happened to
  move. Percent lists need a baseline floor or $0.02 → $0.20 cards fill them; the floor is a
  four-value allow-list rather than free input because it is part of the memo and CDN keys.
- **Pre-release baselines aren't compared.** A benchmark on real data showed a set released
  2026-01-23 reading as −80% against a 2025-12-15 baseline: the history holds preorder prices
  from before release, and preorders settle hard once boxes open. That is not "the market moved
  this window", so an item released strictly after the baseline date sits the window out
  entirely (lists *and* aggregates — otherwise the set list and the index would still report
  the crash). The printing's own release date is used (a reprint in a later set has its own),
  falling back to its set's; sealed uses the product's (TCGCSV's group `publishedOn`), falling
  back to its set's. An unknown date is compared — excluding it would silently empty a game
  whose provider carries no dates. The dates are a 4-byte day per printing in the per-epoch
  reference's card metadata (+4 bytes on each 12-byte row, ~0.4 MB for Magic) and a separate
  lazily read `(id, day)` list for products, so no window pays a query for them.
- **Implausible pairs are dropped, per finish.** The upstream archive behind the history
  carried $0.03 for Mox Pearl for 167 days, so the two-year window ranked "$0.03 → $3,669.99,
  +12,233,200%" first. The rule is a sub-dime lower price **and** a ≥ 500× ratio: the floor
  alone would drop real bulk spikes, the ratio alone real $1 → $500 reserved-list moves (rare,
  but real); both together are what a placeholder or a dropped decimal looks like, and nothing
  a real market does in one window. Symmetric, because a real price collapsing to pennies on
  the latest day is the same glitch on the other side. Per finish, not per item, so a glitched
  foil price doesn't hide a sane regular move (and vice versa); both finish rules then read the
  surviving finishes, which makes the primary finish "regular when comparable, else foil" — a
  printing whose regular pair is a glitch counts its foil pair in the index rather than
  dropping out. The `%` lists' `min_price` floor already kept most such rows off the `%` lists;
  the guard is for the `$` lists and the aggregates, which have no floor. A flat pair (e.g.
  $0.00 both days) is never implausible: it claims no move.
- **Two market figures, on purpose.** The compared `market` is an index: it sums only items
  priced on both dates, past both pair guards (not released after the baseline, not an
  implausible pair), so a `−3%` means the same printings got 3% cheaper, not that new sets
  joined, old listings dropped out or a placeholder price moved it — and so it covers fewer items
  as the window lengthens (on live data ~101k printings for `day`, ~90k for `year`). Readers
  took that shrinking sum for "the market's value" and asked why it changed with the window, so
  each series also carries `total`: every item priced on the latest complete date, one copy
  each, the same for every window. Making the index whole-catalog instead was rejected (its
  change would mix price movement with catalog churn); recomputing `total` per window was
  unnecessary (it reads one date, which the shared reference already holds). The page shows
  both, with one sentence of the real counts ("N of M priced printings") saying why they differ.
- **No sparkline (yet).** A market-index time series needs one aggregate per day over the whole
  history — exactly the full-history scan this design avoids. If wanted, it belongs in a
  per-day rollup written by the tick, not in a read.

## Set stats

- **Distinct cards for gameplay, printings for the collectible.** A set with five treatments of
  one card would otherwise read as five creatures at that mana value, so colour, curve, type,
  keywords and new-vs-reprint fold printings by identity first; rarity, artists and cost stay
  per printing, because each treatment really is its own collectible with its own rarity,
  painting and price. Both totals ride the payload and the panel says which is which, so a
  percentage never hides its denominator. A card's facts are read across its printings, each
  from the lowest-id printing that carries it, else the first stored face: printings of one
  `oracle_id` share the gameplay facts, but not every printing *stores* them — a
  `reversible_card` printing keeps its type line and mana value per face only, so letting it
  stand for the card would file Sol Ring under `Other`, off the curve (keywords are the union
  over the printings, since an empty list is stored as NULL); a card is **new** if any of its printings here
  is flagged first-printed, so a later treatment carrying the reprint flag can't turn a card
  first printed here into a reprint.
- **Joke mana values stay out of the average.** Un-cards store absurd mana values (Gleemax:
  1,000,000) that one card would let swamp the mean, so a value above 16 (Draco, the highest
  of any real card) is still a `7+` on the curve but not averaged. Deck analysis doesn't need
  this — a deck can't run Gleemax in any format it judges — a set's catalog can.
- **Never-cast cards leave the curve by type as well as layout.** Conspiracies, Attractions,
  Contraptions, Stickers, Dungeons and the casual formats' cards are often filed with layout
  `normal` and a stored mana value of 0, which is not a cost; their front type words keep them
  off the curve (they still count in their card types).
- **Colour identity, with lands apart.** The stored `colors` is NULL on every transform /
  modal double-faced card (Scryfall keeps colour per face), so identity is the only colour
  field that is always right; it is also what the deck composition and the holdings breakdown
  use. Identity would file a dual land as multicolour, so every land gets its own bucket — the
  chart stays a partition of the cards and "multicolour" keeps meaning gold cards.
- **Multi-typed cards count in each type** (the deck composition's rule, not the holdings
  breakdown's first-type rule): "how many artifacts are in this set" should count the artifact
  creatures. The panel says the counts can sum past the card total.
- **The top-five share needs six priced printings.** With five or fewer priced, the "top five"
  is every priced printing and the share is a meaningless 100% — so it is `null` and the panel
  shows only the dearest printings.
- **No memo.** Unlike the market trends (a whole-catalog pass), one set is a single bounded
  read of a few thousand narrow rows at most; the CDN group already absorbs repeat traffic, so
  a per-process cache would add invalidation (prices move each tick) for no measured gain.

## Catalog statistics (almanac)

- **Joke sets are printings, not designs.** Un-sets and the like (`funny`) really were printed,
  so they count in a year's printings — but Gleemax (mana value 1,000,000) would own every
  average and record, and Un-card names/stats are deliberately absurd. Excluding them only from
  the per-card figures keeps both honest; the payload names the set type so a page can say so.
- **Planes, schemes and vanguards are excluded with tokens.** They are real printed cards, but
  never in a deck, and every one is a colourless mana value 0 that would drag the averages and
  the colourless share of the years Planechase/Archenemy shipped.
- **Lands sit out the mana value and colour figures.** Nearly every land is colourless and
  mana value 0; counting them would make "colourless" the biggest colour and the mana curve a
  land-count artefact. They stay in `new_cards` and are reported as `lands`.
- **`as_of` is the sync's finish time, not today.** Upcoming sets are in the catalog with
  future release dates; judging them against the wall clock would make the body a function of
  the request time (bad for CDN/`ETag`, and a memo could straddle midnight). The card sync's
  stored finish time moves exactly when the data does. The cost: a catalog that stops syncing
  keeps judging against its last sync (a set released since stays "future") — the honest
  reading of stale data.
- **Keyed on the price epoch.** The catalog has no epoch of its own; the price epoch is bumped
  at the end of every sync tick, which is also what rewrites cards, rulings and tags, so it
  turns the memo over at the right moments (and a little more often, after a backfill — one
  pass over ~110k narrow rows, cheap). The dummy seed bumps it too when it finishes: it runs
  after `/api/ready`, and a read landing mid-seed once memoised a tag-less, undated answer. The
  `BODY_TTL` backstop covers instances that never see a bump, as for the trends. The memo is a
  configuration of the shared epoch memo (`handlers/shared/epoch_memo.rs`); only the trends add
  a window sub-key and a shared reference on top of it.
- **Colour by the card's own colours, a DFC by its front-face cost.** Colour identity would
  file every card with an off-colour activation in another bucket; Scryfall stores a
  double-faced card's colours per face only, so the front face's cost stands in.
- **Rulings and tags are joined in Rust, not SQL.** A grouped count and per-slug index walks
  folded against the pass's own card map avoid a `cards ⋈ card_oracle_tags` join (and its
  dialect-specific plan) and guarantee the colour pie counts exactly the timeline's cards.
- **Function tags count lands; the colour pie doesn't.** The pie asks what each *colour* does,
  and almost every land is colourless, so lands would swamp that bucket; the function-tag stats
  ask how common a *function* is, and fetches, dual lands and utility lands really are ramp,
  fixing and card draw. Rarity is the first printing's (a later reprint's is often a special
  treatment's), card type the front face's.
- **Tag browse is a mode of the existing listing, not a new route.** Any of `sort`/`dir`/
  `page`/`page_size` switches `/{art,oracle}-tags` to a `Page`; without them the legacy
  `{ data }` body (web autocomplete, CLI) is untouched, and the MCP tools call the `q` core
  directly, so their output can't move. The count order sorts a game's few thousand tag rows
  without an index of its own (the name order and the filter ride `(game, slug)`) — bounded,
  so no migration.
- **Dropped:** "most artists" (artist ids are per printing, and the honest per-card figure needs
  another fold for little reader value) and a per-year "most colours" (boring: five-colour cards
  are rare and constant).

## Reprint statistics

- **Grid printings, not the `prints:` leaf's count.** The leaf counts a folded foil-★ row as a
  printing; this surface ranks and links printings as the catalog lists them, so it follows
  `catalog_cards`. Tokens, art series, memorabilia (gold-bordered reproductions) and oversized
  cards are excluded because they would otherwise top the lists without being reprints of a
  card anyone plays.
- **Basic lands apart.** Basics have hundreds of printings each and would fill the
  most-reprinted list; they get their own `basic_lands` list instead of a silent exclusion.
- **A fixed $5 scope for "due" and "never reprinted".** Unscoped, both lists are dominated by
  cheap 1990s cards nobody is asking to see reprinted; a cheapest-printing floor keeps the
  lists to cards with demand. No parameter: the body is one memo per game, like the trends'
  closed parameter space. "Due" lists only reprinted cards so it doesn't repeat "never
  reprinted"; the Reserved List is excluded from both (it can't be reprinted).
- **The gap guard reuses the trends' constants.** It also drops a few real bulk-common vs
  premium-printing gaps (a 5¢ low needs a $25 high to trip it); a placeholder price topping the
  list is the worse failure.
- **A full pass per epoch, folded in Rust**, mirroring the trends' card metadata read: a
  `GROUP BY oracle_id` would need a second pass for the per-printing extremes and hydration,
  and the pass runs at most once per price update (CDN-shielded). The memo is a configuration
  of the shared epoch memo (`handlers/shared/epoch_memo.rs`), extracted once five features
  had hand-copied the trends' original.

## Stats on a full catalog (the measured follow-up to #825–#831)

The seven stats PRs were verified on the seeded dummy catalog only. This pass measured them on
a real mirror sync (111,138 printings, 4,515 oracle tags / 433,134 mappings, 11,673 art tags /
1,019,825 mappings, 80,918 rulings, 132,320 combos / 471,894 pieces, 2,351 precons) on SQLite
and Postgres 16, plus one account at the play-stats caps (2,000 finished games × 5,000 events
= 10M `life_events`). Cold = the first request after an epoch change, the one that blocks on
the single-flight memo; medians of three runs on a 4-core box.

| surface | SQLite before → after | Postgres before → after |
|---|---|---|
| almanac (four endpoints, one computation) | 3.4 s → 1.9 s | 1.27 s → 0.93 s |
| artists | 3.6 s → 1.4 s | 1.33 s → 0.92 s |
| commander landscape | 1.87 s → 0.80 s | 0.99 s → 0.63 s |
| precon stats | 1.23 s → 1.25 s | 0.70 s → 0.59 s |
| reprints | 1.3–1.4 s (unchanged) | 0.45–0.5 s (unchanged) |
| play stats at the caps (every request) | 2.5 s → 0.74 s | 1.3 s → 0.54 s |
| play stats, 60k events in that table | 32 ms → 20 ms | 370 ms → 19 ms |
| per-set stats (five largest sets) | 20–90 ms, fine | 11–55 ms, fine |
| tag browse mode | 5–16 ms, fine | 6–15 ms, fine |

(The Postgres "before" column was taken after a manual `VACUUM` of the tag tables; on the
freshly synced database the almanac and artists were 1.9–2.4 s — see the vacuum bullet.)

- **Every statement already planned well; the cost was rows through the driver.** `EXPLAIN` on
  both backends showed primary-key and covering-index range scans throughout. Raw `sqlite3`
  runs a 5,000-row card page in ~12 ms where the API spends ~46 ms: sqlx-sqlite costs roughly
  per row and per value, not per index step (a probe over the 110k listed printings: `id` only
  ≈ 0.3 s, ten light columns ≈ 0.9 s, the almanac's twenty ≈ 1.65 s; page size made no
  difference). So **fewer rows pays, fewer columns pays modestly, and a second by-id read of a
  subset does not** — a two-read almanac card pass (light columns for all, design columns for
  the ~33k representatives) was measured slower on SQLite and reverted; selecting `card_faces`
  conditionally saved nothing (it is NULL on 95% of rows). That is why reprints is left as it
  is: eleven of its twelve columns are read on every row.
- **Hence the tag walk aggregates in SQL** (`scryfall::tags::walk_by_tag`): one row per tag
  (`group_concat` / `string_agg` of its targets + `COUNT`) instead of one per mapping turns
  433k / 1.02M rows into 4.5k / 11.7k, still a streaming aggregate over the same covering
  index. The `COUNT` is the exactness guard — a group whose joined value doesn't split into
  exactly that many targets is re-read row by row — so no assumption about what a target may
  contain. Memory stays bounded by the 250-tag page (the largest real page ≈ 3.5 MB).
- **Swap-rebuilt tables are vacuumed by their writer, not left to autovacuum.** The tag,
  rulings and combo ingests delete and re-insert their whole table in one transaction. On the
  fresh Postgres sync autovacuum's one pass landed mid-load: `card_oracle_tags` 0 / 5,113 pages
  all-visible, `card_art_tags` 4,385 / 11,254, `card_rulings` 0 / 3,097 — and an unchanged
  daily re-import never reaches the 20% trigger again. Every "index-only" scan then paid a heap
  fetch per row (`Heap Fetches: 21252` for a 20,000-row page): the stats walks, but also the
  `otag:` / `art:` search leaves and the tag browse. A manual `VACUUM (ANALYZE)` cut the tag
  reads from 709 → 254 ms and 819 → 462 ms, so each swap now runs it after its commit; a fresh
  sync with the fix leaves all seven tables fully all-visible. Two Postgres details were needed
  to make that true under `synchronous_commit = off`: `VACUUM` won't mark a page all-visible
  for a commit whose WAL isn't flushed (hence the swap raising a transaction-local
  `synchronous_commit` from `off` to `local` — one flush per swap; `local` rather than `on`
  so it never waits on a synchronous standby, and only from `off` so a stricter setting stays), and an async `ANALYZE` committed between two tables' `VACUUM`s blocked
  the second (hence every `VACUUM` before any `ANALYZE`). Accepted: a read already in flight
  when the swap commits still holds the horizon back; the next changed import catches up.
- **The play-stats index (the follow-up #825 left open).** Nothing covered `counter`: SQLite
  found the sessions through `(session_id, id)`, read every event from the heap and sorted for
  the `GROUP BY`; Postgres seq-scanned the table — 370 ms even for a 60k-event account when the
  table also holds a heavy one. `(session_id, counter, player_id, source_player_id, delta)`
  seeks to the two counted counters per game and makes the read index-only. It costs ≈ 72 MB
  on Postgres (heap 836 MB) and ≈ 264 MB on SQLite at 10M rows, one more index entry per tap,
  and an undo's `delta` rewrite touches it. The best grouping differs per backend, measured at
  the caps: SQLite aggregates as it walks only when the `GROUP BY` follows the index order
  (1.6 s → 0.5 s); Postgres handed that order switches to a merge-join group aggregate over
  the whole index (1.44 s) against 0.86 s for the chain grouping's hash aggregate. So the
  grouping goes through `Dialect`, and the rows are merged per chain in Rust so the answer
  cannot depend on which ran. A partial index on the two counters was not used: the predicate
  arrives as bind parameters, which SQLite cannot match to a partial index and Postgres only
  can under a custom plan.
- **Commander landscape: read less, scan once.** The prefiltered scan read the whole ~2 KB
  `cards` row to build `CardFacts`; it now selects the fifteen columns the facts need
  (`FACTS_COLUMNS`) through the same constructor the deck analysis uses. `MIN(name)` in the
  per-card combo count forced a heap fetch per piece (Postgres: 166k buffers, 332 ms; SQLite:
  a temp B-tree, 525 ms) although `(game, oracle_id, combo_id)` covers the count — count-only
  it is 55–85 ms, and names are read for the ~25 cards that can reach the top list. Four scans
  of `combos` became one grouped scan. `COUNT(DISTINCT combo_id)` is kept: `(combo_id,
  oracle_id)` is unique in today's data but no constraint says so. The Game Changers read is
  still a scan of `cards` (≈ 90 ms once per epoch); an index for 489 rows wasn't worth a
  write-path cost.
- **Precon stats: one card read instead of a join per chunk.** Postgres planned each 200-deck
  chunk as a hash join that seq-scanned and hashed all 111k `cards` rows (23.8k buffers × 12).
  Reading the referenced cards once and the mapping rows alone removes that; SQLite, where the
  cost was row volume either way, is unchanged. The old statement had no `ORDER BY`, and row
  order decides which name an identity displays (it breaks staple ties) — so Postgres' answer
  followed its join order. The explicit `(deck, board, card_id, foil)` order is SQLite's old
  one, now on both.
- **Left alone, with numbers:** per-set stats (one narrow indexed read, ≤ 90 ms for a
  5,742-card set), the tag browse (a bounded sort of ≤ 11.7k rows, ≤ 16 ms), reprints (above).
  No pure CPU stretch between awaits exceeds ~100 ms after the tag walk, so nothing moved to
  `spawn_blocking`. Not investigated here: sqlx-sqlite's `row_channel_size` (a pool-wide
  option), and the boot-time background passes that hold SQLite's single connection for
  several seconds after start.

## Artist links (the exact-artist leaf)

- **`a=` is ours, not Scryfall's.** Scryfall's `a:` is a substring, and the stats pages' artist
  links used it — so "Ann Lee" listed "Joann Lee", and a short name ("Kev") every longer credit
  holding it. The links now open `a="<name>"`: the name must be a whole run of the credit's
  ` & ` / ` // ` parts. `=` was free (on a text column it had meant the same substring as `:`),
  reads as "exactly" the way `c=` / `cn=` already do, and keeps `a:` exactly Scryfall's.
- **A string leaf, not an id-aware one.** The stats fold reads `artist_ids`' count to keep a
  one-id duo (`"Greg & Tim Hildebrandt"`) whole; the leaf could too, but `artist_ids` is not in
  `idx_cards_listing`'s `INCLUDE` (full at Postgres' 32-column cap) while `artist` is, so the
  id-aware leaf turned the listing's index-only scan (~1.3k buffers) into a full heap scan
  (~27k) on every artist link. The price is one rare over-match — a link for one half of a
  one-id duo also lists the duo — documented rather than paid for on every click.
- **Separators are interchangeable.** The leaderboard cuts ` // ` and the set stats don't, and
  the card page links a whole credit (`"A // B"`), so the leaf reads ` // ` as ` & ` on both
  sides: every name either fold yields, and every whole credit, is a run that finds its own
  printings.

## Images & assets

- **Image caching:** the proxy mechanics (lazy first-view download to
  `<DATA_DIR>/images`, the `scryfall.io` allow-list, redirects disabled, concurrency
  cap 8, `CDN_MODE`) are in `docs/api-contracts.md`. The posture: a bulk image download
  is deliberately avoided (hundreds of GB) — images cache lazily, per view. The image
  route is public and card ids are enumerable, so
  it's open to scripted disk-fill / bandwidth-amplification abuse — there's no per-IP
  rate limit, cache budget, or eviction yet (the same open posture as the dataset
  mirror; the per-IP limiter deliberately classifies the image/icon routes out of
  the public-catalog quota, since one grid page load fires dozens of art
  requests). Set icons go through the
  same cache (`.../sets/{code}/icon`, `image/svg+xml`), so the provider is hit only
  once per asset rather than hotlinked on every view. `CDN_MODE=true` (fetch-and-serve
  only, no persistence) only makes sense behind a caching CDN — without one every view
  re-fetches upstream, so it's off by default.
- **Object-storage image store (`IMAGE_BUCKET_*`):** on ephemeral disk (App Platform) the
  only option used to be `CDN_MODE`, so every CDN cache miss — a cold edge, an evicted
  object, a new PoP — re-fetched from Scryfall, which asks apps to keep their own copy
  rather than re-download (its Oct 2026 policy), and an upstream outage then broke every
  not-yet-edge-cached image. A configured S3-compatible bucket is a durable backing store
  for the *same lazy cache*: an object is written only after a live view missed it and the
  provider answered 2xx, so it is one provider fetch per asset per image version, not a
  bulk mirror (the fingerprint build's `fetch_bytes` neither reads nor writes it). The bucket wins over disk
  and `CDN_MODE` so the App Platform spec can keep `CDN_MODE=true` (the CDN stays the first
  line; the bucket is what the origin falls back to instead of Scryfall). A re-scanned
  image (a spoiler-season low-res scan replaced by the real one) **is** refreshed, lazily:
  the version is the `?<epoch>` Scryfall appends to every image URL — exactly the card's
  `image_updated_at` — which the bulk sync already rewrites into `cards.image_*` every tick,
  so the current version is in the `source_url` the cache is called with. Scryfall's
  `/cards/manifest` reports the same `image_updated_at`; using it would be a second,
  paginated, 10-requests/min-limited sync for no new information. The store records the
  version in place — bucket metadata (`x-amz-meta-source-version`), disk mtime — rather
  than in a versioned key, so the key layout is unchanged and no orphaned objects pile up.
  A copy strictly older (`<`, never `!=`, so two instances or an older DB snapshot never
  ping-pong) is re-fetched on the next live view and overwritten. Every refresh attempt —
  success, failure or empty body — is remembered under its own negative-cache key for the
  6 h window, so a stale copy costs at most one provider request per version per window
  per process (a store that can't take the write, or a Scryfall rate-limit, must not turn
  into a re-download per view — before refresh existed a stored copy never cost a provider
  request); a failed refresh or failed write serves the old image (better than none) until
  the window passes, and never turns into a 404. A coarse-mtime filesystem (FAT/exFAT,
  some SMB) that rounds the stamped mtime below the version gets "now" instead, else every
  view would re-refresh. Objects written before versions were recorded carry no metadata: one
  counts as fresh only if its `Last-Modified` is at least 2 days past the version, because
  an object fetched between an image update and our next sync went through the *old* URL,
  which Scryfall's CDN may still have answered with the old bytes — the margin costs one
  extra re-fetch for such objects, which are then marked, so it can't loop. Disk takes no
  margin (a legacy file's fetch-time mtime and a marked file's version mtime look the same,
  and a margin would re-fetch on every view until it elapsed), accepting that small race.
  Set icons stay unversioned (their URL timestamp isn't a per-asset image version, and they
  effectively never change). The known limit: the HTTP layer still answers
  `Cache-Control: public, max-age=2592000, immutable` on an image URL with no version, so a
  browser or CDN already holding the old image keeps it for up to 30 days, and plain
  `CDN_MODE` (no bucket) has no store to refresh — closing that needs a version on the
  public image URL, a wire change deliberately left out. The store is an optimisation, never a point of failure: every non-`200`/`404`
  bucket answer is a miss that falls through to the provider, a failed PUT still serves,
  and both log at warn throttled to one line a minute (a bad key must not log per view —
  the #214 lesson below). The PUT runs in a background task so a slow store never holds a
  response, and a transport-level failure (connect/reset/timeout, not an HTTP status)
  skips the bucket for 30 s so a hung store costs one timeout per window, not one per miss.
  Two simultaneous misses may both download and PUT the same
  object; that's idempotent, and cheaper than a second bucket round-trip on every miss.
  Signing is `rusty-s3` (sans-IO presigned URLs on the existing `image_http` client), so no
  second HTTP stack or crypto provider; credentials are boot-validated all-or-nothing and
  redacted in `Config`'s `Debug`, and a presigned URL is never logged.
- **Scryfall's WebP renditions (1 January 2027 cutoff):** Scryfall retires the
  `small`/`large`/`border_crop`/`art_crop` JPEGs and renames `normal` to `jpeg`. Reading
  only the old keys would NULL `image_normal` on the next sync and blank every card, so the
  stored columns stay **semantic size slots** and ingest fills them from one mapping
  (`ImageUris::slot_*`, shared by the card and each face): `small` = `thumb` (WebP),
  `normal` = `jpeg`, `large` = `display` (WebP), `art_crop` = `art` (WebP), `png` = `png`,
  each falling back to the legacy key. No new columns, no wire change, the public `size=`
  names unchanged. `normal` deliberately stays a JPEG — it's what API/MCP clients link and
  the card page's `og:image` (some preview scrapers don't render WebP); preferring `grid`
  there is a one-line switch. Because the format now varies per size, extension /
  `Content-Type` / cache key come from the stored URL (`images::image_format`), never the
  size; the switch is self-healing — until the next card sync a size still resolves to its
  old `.jpg` URL and caches under `….jpg`, afterwards under `….webp` — and the old `.jpg`
  disk files / bucket objects are simply orphaned (deletable; no legacy-key lookup). No
  migration or version bump forces this: the next new Scryfall bulk file re-runs the full
  card import and the upsert's changed-row guard rewrites every row whose URLs changed
  (one-off ~100k-row rewrite bumping `updated_at`, by the existing writer; the evaluator's
  `updated_at` narrowing just scans everything once). `size=png` is still fetched
  server-side (the "pipe into your own processing" use Scryfall keeps) but falls back to
  `large` when the card has no PNG or the provider refuses it — the refusal is negatively
  cached, so that costs no extra upstream hit per view; the SPA's zoom no longer asks for
  the PNG at all. The fingerprint build now hashes the WebP `thumb` (decoded by `image`'s
  pure-Rust `webp` feature); same scan at the same 146×204, the hash differs from the
  JPEG's by 2–6 of 256 bits (measured on five cards; distinct cards sit at 72–114), far
  inside the match distance, so `FINGERPRINT_ALGO_VERSION` is not bumped.
- **Negative cache (issue #214):** a positive cache-miss persists to disk, but a
  *failure* has nowhere to live — so a URL the provider `403`s (the TCGplayer product CDN
  does this for products with no art; `has_image` is derived from the provider metadata
  and over-reports) was re-fetched, re-logged at ERROR, and returned as a **500** on every
  single page view. The proxy now treats a definitive upstream `4xx` (all but `429`/`408`,
  which are transient) as [`ImageError::Unavailable`] → a **404**, and remembers it
  in-process for 6h so the dead URL isn't asked again within the window (`5xx`/`429`/timeout
  stay a retryable **502**, uncached). The cache is a plain `Mutex<HashMap>` keyed by the
  asset's cache path, TTL-checked on read and lazily pruned at a soft cap of 8192 entries —
  deliberately not per-deployment-tunable (a constant, not an env var) and not persisted
  (a restart re-probes each dead URL once, which is cheap). The TTL is a compromise: too
  long strands an image the provider adds later, too short brings the log spam back.
  Log levels follow the same rule: the diagnostic line for a definitive `4xx` (URL, status,
  edge headers, a ≤ 200-char body snippet) is emitted only when the provider was actually
  asked, so at most once per asset per window — at **warn** for a Scryfall host (the
  catalog says that art exists, so a refusal is abnormal; during an upstream outage the
  snippet is what names the cause) or an unusual status, at debug for the TCGplayer CDN's
  routine `403`/`404` and for a refused Scryfall `/png/` rendition (expected after the
  2027 cutoff; the proxy falls back to `large`). A routine line whose debug level is off
  captures nothing — no body read. A negative-cache hit never re-logs above debug. With
  redirects disabled, a `3xx` is definitive too (`Unavailable`, negatively cached): its
  HTML stub is never served, written or uploaded as an image.
- **Mana symbols (`mana-font`):** card `{…}` symbols render via the bundled `mana-font`
  icon font (`ManaSymbols.vue` + `lib/mana.ts`), so they work offline and aren't
  hotlinked from Scryfall. Two trade-offs: (1) the package's shipped `@font-face` lists
  only woff/ttf/eot/svg, so `web/src/assets/mana-font.css` adds a woff2 source loaded
  *after* the package CSS to win the cascade (browsers fetch only the ~187 KB woff2) —
  but importing the whole package CSS still makes Vite emit the shadowed legacy Mana
  formats **and** the entirely-unused MPlantin family (~3.5 MB) into `dist`; those are
  never downloaded by any browser (deploy-size only). Trimming to a generated
  symbol-only CSS (à la `sld_drops.json`) is possible future work. (2) `{HW}`/`{HR}`
  half-coloured mana (a couple of Un-set joke cards) has no single mana-font class —
  mana-font renders it via a wrapper `<span class="ms-half">`, which our one-`<i>`-per-
  symbol component doesn't emit, so those tokens fall back to literal `{HW}` text.
  (3) **`ms-*` collides with Tailwind:** mana-font's generic-mana classes (`ms-0`…`ms-20`,
  `ms-100`, `ms-1000000`) are spelled exactly like Tailwind's `ms-<n>`
  (`margin-inline-start`) utilities, and Tailwind v4 emits a utility for any such literal
  it finds while scanning sources — a single `'ms-10'` inside `lib/__tests__/mana.spec.ts`
  was enough to give every `{10}` cost `margin-inline-start: 2.5rem` (`{100}` got 25rem).
  Which numbers broke therefore depended on which class names happened to appear as
  strings anywhere in the repo, so the fix neutralises the family rather than individual
  numbers: `web/src/assets/mana-font.css` resets `margin-inline-start` on `.ms`, unlayered,
  which outranks Tailwind's `@layer utilities` regardless of specificity or import order.
  Don't add a *left/start* margin to a mana icon anywhere else — that reset is what stands
  between the icons and the utility namespace (the inter-pip gap in `ManaSymbols.vue` is
  deliberately on the *end* side).

## Visual card scanner

- **Approach — perceptual hash, not a learned embedding.** A card is identified by a
  256-bit DCT perceptual hash (pHash) of its image, matched by Hamming distance. The
  decisive reason is **cross-implementation parity**: the reference index is built in
  Rust (`api/src/phash`) and the query is hashed in the browser (`web/src/lib/scan/
  phash.ts`), and the two must agree closely or the distance is meaningless. Both sides
  run the *same* integer grayscale + box downsample + DCT against a **shared basis
  table** (`scripts/gen_phash_basis.py` generates identical f64 constants for both
  languages), so parity is guaranteed by construction and pinned by golden fixtures in
  both test suites. A learned embedding would be more robust but would require shipping
  and running one identical ONNX model on both sides (float-nondeterminism caveats) plus
  a heavy client bundle — deferred behind the `algo_version` upgrade seam. The trade-off
  is honesty about accuracy: pHash identifies a card's *art* well but **cannot** separate
  printings that share art (reprints, borderless, alt-art) — which is exactly why the
  scanner is **hybrid** (below), not a pHash-only replacement.
- **Hybrid, not a replacement.** The visual match resolves *identity* (which card); the
  existing OCR of the collector-number + set line (`lib/scan/match.ts::matchPrinting`)
  resolves the *exact printing*. Full-card pHash mathematically discards the tiny
  set-symbol / collector signal that distinguishes reprints, so replacing OCR with pHash
  would regress printing accuracy — the two are kept complementary.
- **…but the visual ranking outranks the set line, because they answer different
  questions.** pHash is the *only* signal that separates a card's treatments (normal vs
  borderless vs full-art — different artwork, wholly different hashes); the set line is the
  *only* signal that separates same-art reprints (different set, near-identical hashes). So
  `matchPrinting` takes the closest ranked printing and lets the set code arbitrate **only**
  among printings within `VISUAL_TIE_BITS` (16) of it — the band that separates "same art,
  different set symbol" (a few bits) from "different art" (tens). A set code can no longer
  promote a printing the fingerprint clearly ranked worse. Ordering them the other way round
  was a real bug: a set-code-only hint resolved to "the newest printing in that set", but a
  card's treatments share a name *and* a release date, so the printings listing
  (`released_at DESC, name ASC, id ASC`) tiebreaks on the row id — the scanner opened on an
  arbitrary treatment, often a full-art the camera plainly hadn't seen. Two asymmetries are
  deliberate: a clean set **+ collector number** read still wins (the number is the one OCR
  signal that separates a set's own treatments) unless the fingerprint ranked that exact
  printing far worse, which means a misread digit; and a set code whose printings the scan
  never ranked keeps its old meaning, since a missing fingerprint is no evidence against it.
  The auto-pick also paginates until the closest ranked printing is loaded — the ranking is
  global, so picking from a prefix would settle for the best of an arbitrary slice.
- **Storage / NN search — opaque BLOB, no vector extension.** Fingerprints live in a
  narrow `card_fingerprint` table (never a column on the wide `cards` row) as a 32-byte
  BLOB/BYTEA, **never queried by content in SQL**. Nearest-neighbour is a brute-force
  Hamming scan in memory (`FingerprintIndex` in `AppState`, rebuilt after each build/sync)
  — ~20 ms over ~90k entries × 56 variants — so there is no pgvector / sqlite-vec, no dialect-specific
  popcount, and behaviour is identical on SQLite and Postgres (the DB only ever does
  insert/upsert/select-all). Query-time cost to the (weak) prod Postgres is therefore
  **zero** (bar dressing the
  matches and, for a set-line hint over a full list, a few indexed lookups); only the off-request-path enumerate-pending walk touches it, as an
  index-bounded `cards.id` range scan.
- **Sourcing — the one sanctioned bulk image fetch.** Building the index needs every
  card image once, which collides with the "never bulk-download" posture. Resolved by
  making the build **opt-in and off by default** (`FINGERPRINT_BUILD_ENABLED`): only the
  operator's index-building instance runs it, at the smallest useful size (`small`,
  146×204), through the same downloader (`ImageCache::fetch_bytes`, the shared 8-way cap
  + host allow-list), **hashing and discarding** each image (nothing written to
  `<DATA_DIR>/images`). The derived index (~3 MB for ~90k) is distributed via the
  existing dataset mirror, so every ordinary self-host imports it and fetches **zero**
  images — the guarantee stays literally true for self-hosts. This is within Scryfall's
  guidelines: their documented rate limit governs the **API** (`api.scryfall.com`); the
  **image CDN** (`cards.scryfall.io`) is **not** rate-limited, and Scryfall supports
  resolving many images from bulk-data URIs. So the build applies no artificial
  per-request delay — the shared 8-way concurrency cap is its only politeness bound.
- **Privacy.** Matching is server-side but the photo never leaves the device: the browser
  computes its fingerprints locally and uploads only those (at most 80 small, non-reversible
  32-byte vectors) and, when it could read them, the card's set code and collector number, to `POST /api/games/{game}/scan`. The endpoint is auth-gated (scanning builds a
  signed-in user's collection) and `no-store`.
- **Crop correctness wins at the frame edge.** A clipped card cannot produce the tight
  full-card crop that pHash and printing OCR need, so both browser detectors reject contours
  and corners inside a small scale-aware frame inset rather than allowing a convex hull to
  invent a boundary corner. The outline tracker also treats unsupported corner movement as
  a miss instead of blending it toward the edge. Capture re-detects at its higher resolution,
  requires the first quad to agree tightly with the green lock, and only pools later burst
  frames whose geometry and pHash still belong to that card; a failed first-frame check asks
  the user to move the whole card inside the frame. This
  deliberately trades a little edge-of-view recall for reliable crops while retaining the
  glare/finger hull recovery and the live loop's bounded mobile cost. The same posture
  extends to region-of-interest crops: a contour touching an *artificial* crop edge is
  skipped outright (neither candidate nor clipped-card blocker) — only crop sides that
  coincide with the real camera frame keep clipped-card semantics — so a windowed search
  can never invent a corner the full frame would not have produced.
- **Busy-background lock-on: escalate evidence, never loosen gates.** In the scanner's
  guided modes the OpenCV detector is an escalation ladder over one shared grayscale+blur
  (`opencvDetect.ts` orchestrates; candidate gating lives in `opencvContours.ts`,
  mode-aware selection in `quadSelect.ts`, window geometry in `guidedDetect.ts`):
  median-luma Canny (the historical pass) → a fixed low band (a superset edge map for
  soft or luma-mismatched edges the median thresholds sit above — a bright region drags
  the luma median far past a weak card edge; the card typically surfaces as the hole its
  border moat leaves in the closed texture blob) → the Otsu retry. The plain
  (default) mode is deliberately NOT the ladder — it stays the historical median-band +
  Otsu pipeline, behaviour-compatible, so non-scanner callers can never see a
  card-identity change. Each guided band tries its morphologically closed map then the
  raw one (the 5×5 close both bridges glare breaks *and* glues the outline to clutter —
  the raw map preserves topology when gluing is what defeated the closed pass), and
  clipped-card blockers are per-mask, so one band's merged blob can't veto another's
  clean candidate. A pass's winner returns early only when two orthogonal evidence
  checks agree — perimeter support (sides trace real edges; inverts on grid textures,
  where a texture-aligned phantom out-scores a true quad whose sides bow a pixel) and
  interior-ring emptiness (the card's border moat; the one signal busy texture cannot
  fake) — otherwise the ladder continues and the best support+interior-weighted winner
  is returned at the end; an ambiguous pass (two near-tied spatially distinct
  candidates, after same-card-tolerance dedup) refuses the whole frame rather than
  letting an earlier pass's banked winner shadow it. Selection is spatially aware
  without weakening geometry: acquisition gates hard on distance to the on-screen guide
  (up-weighting near-guide candidates), a first detection stays *tentative* (no green)
  until a consistent second confirms it (`cardLock.ts` wraps `quadTracker`, and resets
  it when a track is lost so the tracker's retained memory of the old card can't veto a
  legitimate reacquisition), and once locked, ticks search only a padded ROI around the
  prior in tracking mode — clutter outside the ROI simply vanishes — with a
  prior-associated, fallback-free full-frame retry on the second consecutive miss, so
  the lock can never jump to an unrelated object. ROI crop sides within the camera
  frame's safety inset keep physical (clipped-card) semantics; truly artificial crop
  sides make a touching contour neither candidate nor blocker. The capture path threads
  the tracked quad as its prior (ROI-first, capture-strict association, then
  full-frame; the historical tight-agreement gate stays as defense in depth) so
  whatever pass produced a busy-background live lock is reproducible at capture
  resolution — previously an unconditioned full-frame re-detect could fail at commit
  time even with a correct green lock. Costs stay bounded: fallback bands run on a
  1-in-3 miss cadence full-frame, always on (cheap) ROI crops. Deliberately *excluded*
  for now — Hough-line quad assembly (no reproducible failing scene needs it; highest
  false-positive and perf risk), adaptive thresholding, `minAreaRect`, and any learned
  segmentation. Known pre-existing edge case (unchanged by this work): a card whose
  bounds fill >95% of the frame registers no clipped-card blocker (the near-full-frame
  guard reads it as the viewport), so a crisp printed inner frame there can win — the
  guard cannot be removed without breaking the hole-contour mechanism on portrait
  phones, where the closed texture blob legitimately fills the frame.
- **A hidden page holds no camera.** Leaving the scanner without stopping it — switching tabs,
  pressing home, the app switcher, a screen lock, closing the browser — used to leave the
  camera open: the capture indicator kept burning behind an app that was, as far as anyone
  looking at the phone could tell, filming from the background; the stream kept costing
  battery; and the detection loop's `setTimeout` chain was throttled to a crawl by the
  background tab, so the resumed viewfinder showed a stale frame anyway. So `useCardScanner`
  releases the stream on the first sign the page stopped being visible, through the shared
  `composables/usePageHidden.ts` seam. Three parts of that are load-bearing. **(1) It is two
  events, latched.** `visibilitychange` alone misses a teardown that goes straight to
  `pagehide` (and mobile backgrounding fires both), so both are listened to behind a
  fire-once latch that re-arms on `pageshow` — an un-latched pair double-releases the camera
  and double-submits the tentative card. **(2) Resuming is a tap, never automatic.** Camera
  permission is already granted at that point, so re-opening on `visible` would silently film
  a user who came back to the tab for something else; the idle surface instead says why the
  camera went off (`interrupted`) and offers "Resume scanning". **(3) The tentative card is
  saved on the way out**, the same loss-prevention contract Stop and route-leave follow — it
  matters *more* here, because a backgrounded mobile tab can be discarded by the OS without
  ever firing unmount, making the hidden event the last moment that card can be written at
  all. It stays best-effort: a save that fails leaves the match on screen to retry, and an
  unwanted add is one tap of Undo in the session log. Unlike Stop and route-leave, this
  finalize can run **with a capture in flight** (tap Scan, then leave) — which is why it clears
  only the match it actually saved (`match.value === pending`, or the capture's own
  `startMatch` swap lands first and a card that was scanned but never written gets wiped), and
  why a successful `commitCurrent` **rebases `seedBase` to the counts it just wrote** in
  `useScanSession` — the auto-advance commit and this one target the same panel and share
  `commitInFlight` only while one is in flight, so without the rebase the second writes the
  same absolute counts again and logs a second entry for one physical card. The same hidden event also cancels an
  in-flight `getUserMedia` (via the existing generation counter), so a permission grant that
  lands after the user left stops its own orphaned stream instead of going live on a page
  nobody is looking at.
- **The session log is the record of what the scan page's own surfaces wrote.** The page has
  two ways to add a card: the camera, and the add-by-name box that exists precisely because
  some cards won't scan. Both write the same absolute counts to the same collection, so a log
  that only knew about the camera made the running tally read short and left the manual add as
  the one add in the session with no one-tap Undo. The quick-add surface therefore reports each
  landed write upward — a **callback prop** on the two inner hops (tile → dialog), then an
  optional `saved` event from the box, which every other host simply ignores — and
  `useScanSession.logManualEntry` files it. That prop/event split is load-bearing: a debounced
  save resolves a round-trip late and the editor flushes a pending edit on unmount, so "tap
  `+`, tap Done" reports *after* the tile and its dialog are gone, and Vue's `emit()` returns
  early on an unmounted instance — an event there is silently dropped, landing the copy in the
  collection with no row, no Undo and no rebase. Only the box, which outlives the dialog it
  opens, is safe to report through an event. Four things make the rest safe to rely on.
  **(1) `previous` is the burst's baseline, not the last tap's.** `useOwnedCountEditor`
  debounces, so three taps on `+` are ONE write; reporting the count from before the last tap
  would give the row an Undo that walks back a third of what it added. The editor snapshots the
  counts on the first adjustment after a clean state and clears that snapshot only when a save
  no later edit has overtaken lands — so an edit that arrives mid-save makes BOTH of that
  burst's writes report the same baseline, rather than the second appearing to start from
  nowhere. **(2) The log folds a burst into one row.** A write continuing the newest row
  updates that row instead of stacking, so "undo the Sol Rings I just added" stays one tap; a
  burst that walks itself back to its start drops the row entirely rather than leaving an Undo
  that restores what is already on screen. Only a `manual` row is folded into: a scanned row is
  its own physical card. Continuation is decided against **the row's last write**, tracked in
  `lastManualWrite` — matching the row's own `previous` instead only ever caught case 1's
  overlap in the burst that *opened* the row, so the second save of any later burst unshifted a
  duplicate row overlapping the first: a stale "Now N" above a newer one, both chips counting
  the same copies, and an Undo on the older walking the card back past copies the newer row
  still claimed. **(3) A manual write rebases the tentative match**, the same way Undo does,
  through the one `rebaseTentative` seam — writes are ABSOLUTE, so a quick-add to the printing
  the panel is holding would otherwise be silently overwritten when that panel commits.
  **(4) A failed save reports nothing**, so the log never offers to undo counts the server
  never took. Known gap, deliberately left open: a history row opens the shared card modal,
  whose own `CollectionControls` are a *third* writer of the same holding and outside this
  contract — its edits are neither logged nor rebased, so an Undo on the row beneath can walk
  the card back past them. That is the standing hazard of two live absolute-count editors, not
  something the scan page can fix from its side; wiring a global modal into a page-local log
  would need a seam that does not exist yet.
- **Which number a scan went into is stated, not inferred.** The finish is decided visually,
  off a printed ★ the detector can miss or imagine, and it is the one part of a match the
  user is most likely to need to correct. So the match panel says it in words before the card
  commits ("Adding 1 foil copy") and tints the row it lands on, and each history row carries
  the same change as a chip — foil in amber, regular in the primary hue, worded by the one
  `lib/holdingDelta.ts` seam so the tentative panel and the committed row can't describe the
  same card differently. The delta is `target − owned` and is suppressed until the holding has
  seeded, for the same reason `(had N)` is: until then `target` still carries the *previous*
  card's counts, and a delta across two cards is fiction. History rows price the copy through
  `finishUsdPrice`, so a foil add shows the foil price rather than the tile-style regular one.
- **The query is conditioned; the index is not.** Each frame is hashed under 14 corrections
  (insets −2.5/0/2.5/5% × 0/±3°, plus 7.5% and 10%) sampled straight from the frame, so a
  variant reaching past the outline sees real pixels, not black wedges. The query's 32×32 luma
  grid is then contrast-equalised (`equalizeGrid.ts`) before the DCT. The references stay on the
  plain hash, so there is no `algo_version` bump or image refetch, and anything comparing two
  camera pictures (burst check, `cardPresence`) uses the plain hash too. On 960 *simulated*
  mixed/hard scans against 7,107 references, right-name-first went from 888 to 952 with the
  mean-of-four score below. An index-side `algo_version` 2 (bigger hash, art
  crop, chroma) added about 4 more in the same benchmark — not worth the refetch.
- **Equalised hashes name the card; plain ones order its printings.** Equalising only the query
  washes out the faint differences between printings of one artwork: right-printing-first on
  clean, blurred, noisy and colour-cast scans fell from 381 to 357 of 420 (held-out simulated
  scans of cards with two or more printings in the index, no set line). So a scan also sends 8
  plain hashes (outline and 2.5% inset, two frames, both ways up) as `printing_fingerprints`,
  the server returns each match's `printing_distance`, and `printingRanks` orders the chosen
  card's printings on it: 382 of 420. When no printing comes within 45 bits the picture is too
  poor for plain hashes and the equalised order stands, which keeps the mixed/hard gain (165 of
  210, from 166). Names can't change: identity, the doubt check and the match order only read
  `distance`. So does `showsOtherPrinting` — on the plain scale two captures of one card
  jittered past the tie 0.8% of the time, splitting identical copies.
- **A card is scored on its four closest variants, not its closest.** With dozens of variants
  the minimum is an extreme value one lucky variant can hand to a stranger, while the right
  card is close under several neighbours (952 vs 943). Ranking uses the exact mean; `distance`
  is that mean rounded.
- **Two frames, 90 ms apart.** One frame scores 949 and two score 952; the second hides behind
  the set-line read. Four were no better.
- **Tiny print is read from the native frame.** Detection and the fingerprint crop stay on a
  frame capped at 1000 px, but the OCR line and foil-star strips are warped from the camera's
  own pixels (long edge ≤ 2560) with the same normalised quad. Both frames come from one draw
  of the `<video>`, so the geometry can't disagree, and only the strips' bounding boxes are
  read back. On 60 *simulated* 1080p landscape captures a slightly soft card's set + number
  read went from 11 to 41. The contrast lift is done on pixels, not `ctx.filter`, so it doesn't
  depend on browser support for that filter.
- **The set line can't hold a scan up.** It only ever helps, so a read waits at most 10 s for a
  loading OCR worker and 6 s per strip (a stuck worker is replaced), then the scan goes on
  without it. A failed load is retried after 10 s.
- **Upside-down cards are asked about, not detected.** A turned card is 112–136 bits from its
  reference (radius 96), so a capture also sends 180° hashes: 2 frames × 14 variants ×
  both ways up = 56, under the endpoint's 64. `hashFrame` reverses each sampled luma plane, which is byte-exact;
  negating the odd DCT coefficients is not, because the downsample boxes are asymmetric. The
  set line is read turned only when the upright read has no collector number, since stray
  tokens parse as set codes. The foil star follows the orientation used.
- **A capture consumes the card in view** (`lib/scan/cardPresence.ts`). It is released after
  600 ms of real absence (no detection *and* the last position no longer looks like the card),
  or when the picture under the held outline is ≥ 68 bits away for three mutually consistent
  ticks. Measured on 110 cards: same card ≤ 64; of 11,990 different-card pairs four are
  under 68, none under 64 — narrow, hence the three ticks. Identical copies swapped in place count as one card on purpose: a missed copy is
  visible, a silent extra isn't. Stopping the camera doesn't release the card.
- **Torch and focus constraints travel together and alone.** `applyConstraints` replaces the
  whole set, and Chrome refuses mixing image-capture constraints with size ones.
- **An exact set line may settle a close identity call.** The name is the closest visual match
  unless set code **and** collector number exactly key one other candidate within
  `IDENTITY_GAP_BITS` (24) of it (`match.ts::matchIdentity`). OCR misreads digits, so a
  far-worse candidate never wins; a set code alone, or a near-miss code, never changes the
  name.
- **The same card seen again is a better read, a second copy, or an offer.** A better read
  re-resolves only an auto-picked printing with unedited counts. Hands-free, a `fresh` capture
  of the same printing is one more pending copy; one that clearly shows another printing (exact
  set line, or artwork more than a tie closer) is its own card. By hand, or when the card never
  left, nothing is counted: the dock offers "Add another copy", because a second tap is usually
  a retry.
- **Hands-free never loops and never talks over the user.** `useAutoCapture` makes one attempt
  per `autoReady` rise, waits while a commit problem, count error or missing index needs the
  user, and never scrolls away from the camera. It is off by default because it commits the
  previous card without a tap.
- **Confidence is the lead over the next card, not the distance.** The server's radius (96)
  rejects almost nothing: a card missing from the index still finds a neighbour within it. What
  separates right from wrong is the gap to the nearest candidate of *another name*: in a
  synthetic benchmark, a gap of 6 bits or more accepted 97.7% of scans with 0 of 469 wrong,
  against 4.6% of unknown cards. Below that a match is *uncertain* (`match.ts::isUncertain`)
  unless the set line exactly keys it, and the page says so. By hand that is only a warning,
  since the user is looking at the panel. Hands-free nobody may be, so it takes one more look
  and then waits for a pick, an edit, Add or Discard.
- **A doubtful hands-free read never acts on the card already on screen.** It could be that card
  misread, a second copy or a new card, so nothing is committed or counted. The page says so,
  pauses, and gives the card back to the camera (`release()`) once the one on screen is
  finished, if it is still in view. Correcting the card on screen does not cancel that; only
  counting the held card does (Add another copy, a + on the same-card offer, adding by name, or
  a scan by hand). A card refused by a failed save waits the same way; one met by a busy panel
  is given back at once. Leaving waits at most 5 s for a capture in flight, and an offline scan
  fails at once instead of being held.
- **A scan that finds no card says why** (`scanProblem.ts`): unrecognised, offline, server,
  rate-limited or no index. All leave the card on screen untouched. The empty-index 404 carries
  `code: "scanner_unavailable"`, so a client never mistakes an unknown game for it.
- **Every face with an image of its own is indexed.** The build hashes the front (`face_index`
  0) and each later face that stores its own image (transform, modal DFC, reversible,
  double-faced token), so a card scanned back-up is still recognised; the answer stays one
  match per printing and `ScanMatch.face_index` says which face it was. A split / adventure /
  flip card is one image and stays one entry. Pending work is decided per `(card, face)`, so an
  index built when only fronts were hashed backfills just the backs — no `algo_version` bump,
  which would have refetched every front. `art_series` backs are left out: near-blank panels or
  the provider's placeholder, ~2,800 near-identical hashes that would crowd real candidates out.
- **The set-line hint surfaces, it never fabricates.** `top_k` can cut off the right printing
  of a much-reprinted card. The client may send the set code + collector number it read; when
  the list is full and the printing they name is within `FINGERPRINT_MAX_DISTANCE`, it is
  appended at its true distance (hence `top_k + 1`), else — when no printing of its card is
  listed — the closest supported sibling. A hint can neither add anything outside the radius nor
  reorder anything; a list short of `top_k` already holds everything, so no lookup runs.
- **Detector readiness is explicit.** The npm-bundled OpenCV runtime is a multi-megabyte
  payload that compiles embedded WASM on the main thread. The dedicated scanner route starts
  warming it as soon as its signed-in page (`ScanWorkspace`) mounts — never for a signed-out
  visitor, whose `/scan` is a static prompt — overlapping that cost with reading and camera
  permission rather than waiting for the live preview. The ordinary warm-up window does not
  run the lightweight detector: letting that weaker algorithm establish a lock and then
  switching geometry underneath it made cold production loads behave differently from warm
  local ones. The fallback remains available only after a real load failure, is visibly
  labelled in the camera overlay, logs the underlying error, and retries when the camera is
  started again. Do not move the import into global app startup or route-chunk prefetching —
  opening the mobile navigation prefetches `/scan`, and must not make every user download
  OpenCV.
- **OpenCV loads through a one-line ESM wrapper — a production-only interop trap, not a
  network failure.** `@techstark/opencv-js` is a UMD/CJS module whose **`default` export is a
  real `Promise`** that resolves to the initialised `cv`. A *direct* dynamic
  `import('@techstark/opencv-js')` makes the production Rolldown build insert its CJS→ESM
  interop (`__toESM`) into the import's own `.then`, which re-wraps that promise in an object
  built with `Object.create(Object.getPrototypeOf(promise))` — it inherits `Promise.prototype`
  (so `instanceof Promise` is true) but holds no internal promise state. Returning that
  fake-thenable through a `.then` chain makes the runtime call `Promise.prototype.then` on an
  incompatible receiver and **throw** (`Method Promise.prototype.then called on incompatible
  receiver`), so `loadOpenCv` rejected and the scanner silently ran the basic detector — **in
  the production build only** (the Vite dev optimizer hands the module over in a shape that
  doesn't trip the interop, which is why it "worked locally"). The fix is `opencvRuntime.ts`, a
  local ES module that *statically* `import cv from '@techstark/opencv-js'` and re-exports it;
  `loadOpenCv` dynamically imports **that wrapper** instead. Because the wrapper is a genuine ES
  module, dynamically importing it yields a normal namespace whose `default` is the real
  promise, and the interop stays local and correct. OpenCV still ends up in its own ~15 MB lazy
  chunk (the wrapper is reached only via dynamic import behind `ScanWorkspace`). The same thenable
  mis-assimilation is why the Node integration spec `require()`s the package directly rather
  than going through `loadOpenCv`. `opencvRuntime.spec.ts` pins the wrapper indirection; don't
  collapse it back to a direct `@techstark/opencv-js` dynamic import (verify a real `vite build`,
  not just dev — this bug is invisible in dev and in `cargo test`/vitest).
- **OCR runtime is self-hosted — no third-party code at runtime (issue #451).** The
  set/collector-number OCR half of the hybrid scanner uses `tesseract.js`, whose browser
  *default* downloads its worker, wasm core, and `eng.traineddata` from
  `cdn.jsdelivr.net` at runtime and runs them with the app origin's privileges (the
  worker's `fetch` carries the session cookie) — a polyfill.io-class exposure the
  pre-launch audit flagged, and a contradiction of the otherwise self-contained posture
  (the sibling OpenCV runtime is npm-bundled). So the same lockfile-pinned files are
  served same-origin instead: the `tesseractAssets()` plugin in `web/vite.config.ts`
  publishes `worker.min.js`, the LSTM `tesseract-core*.wasm.js` builds, and
  `eng.traineddata.gz` under `/tesseract/` (emitted into the build; streamed from
  `node_modules` in dev), and `lib/scan/setLineReader.ts` passes explicit
  `{ workerPath, corePath, langPath }` plus `workerBlobURL: false` — the worker loads as
  a plain same-origin script, so a future `worker-src 'self'` CSP can hold (see
  §Browser security headers). Shape constraints worth knowing before "improving" it:
  `corePath`/`langPath` are **directories** and the worker picks a core by SIMD
  feature-detection against canonical filenames, so the files keep unhashed names and
  can't ride Vite's hashed `?url` assets; unhashed names need revalidation, so they're
  served `public, no-cache` — by the API's SPA fallback, and set explicitly for
  `/tesseract/*` in the two Caddy `file_server` topologies (`deploy/Caddyfile`,
  `deploy/web.Caddyfile`), whose `file_server` otherwise sends no `Cache-Control` and
  would let browsers cache heuristically. That keeps the worker/core JS in step with
  each deploy; the **traineddata is the exception** — tesseract.js consults its
  IndexedDB cache (a versionless key) before ever re-fetching, so a data-package bump
  only reaches browsers that haven't scanned before or whose cached model fails to
  initialise. Acceptable for a model file that essentially never changes; a forced
  refresh would need a versioned `langPath` or `cacheMethod: 'refresh'`. Only the
  `-lstm` cores and the `best_int` traineddata ship, because the scanner pins
  `OEM.LSTM_ONLY` and the legacy engine's data isn't published — requesting a legacy
  OEM finds no legacy core (the missing core URL is a plain-text `404` from the API's
  document handler — `looks_like_file`, § Server-rendered page documents and sitemaps — or,
  where documents aren't served, `index.html`, which `nosniff` stops `importScripts` from
  running): it fails by design, not by accident. A unit spec (`useCardScanner.spec.ts`) locks the
  explicit-paths contract so a refactor can't silently fall back to the CDN. Bonus: the
  scanner now works where jsdelivr is blocked and leaks no usage/IP to a CDN.
- **A scan's destination decides what its counts mean.** The twin surfaces keep the absolute
  rhythm (the panel shows the holding's total, Undo restores it); a binder or deck shows copies
  to put in now, because a binder copy is a slot and a deck row is per section — an absolute
  total there would be a guess about which slot or section the user meant. The deck writer
  starts each write and each Undo from a fresh read rather than the page's cache, since a rapid
  second scan of the same printing would otherwise PUT a count the first write's refetch hadn't
  reached yet; the binder writer's Undo reads fresh too, while its commit accepts a copy up to
  5 s old (its own last write seeds the cache, and a placement is additive — the read only
  names which slots were gaps). Undo reverses only what is still recognisably its own (a slot
  still holding that printing and finish; at most the copies it added) and lists the rest.

## Leagues (pods and league nights over the life counter)

- **Standings are folded from life-counter games, never stored.** A match is played *as* a
  tracked game (started from the league, or an existing one attached), and the standings are a
  read-time fold over the league's matches → their finished games → the seats linked to a roster
  member. The alternative — recording a result on the match — would have been a second place a
  result lives, free to disagree with the game it came from (a finished game deleted, a result
  re-entered). Folding means a deleted game just stops counting, a scoring change re-scores
  history for free, and the life counter keeps its "a finished game is immutable" rule as the
  only guard on results. The cost: every detail read folds the whole league — bounded (≤ 1000
  matches × ≤ 12 seats, a fixed number of queries), and a league is read by its one owner.
- **Results come only from life sessions.** There is no "enter a score" route: a pod that played
  without the counter attaches a game recorded after the fact (or starts one and finishes it
  straight away). One source of truth for "who won", one finish flow, one per-deck record — and
  the league's deck records agree with the life counter's because they read the same seats.
- **Tables for the roster and pairings, one column on the seat.** Members and matches are rows
  because they exist before any game does (a pending pairing, a dropped member keeping a record)
  and need their own identity. Which member sat where is a single nullable
  `life_session_players.league_player_id` rather than a join table, because a seat holds at most
  one member and the column rides every seat read the fold already does. It is FK-less like the
  seat's `deck_id` (deleting a league must not touch the games), written only by the leagues
  module, and *not* on `LifeSeatResponse` — the life counter doesn't need it, and exposing it
  would invite a seat route to write it. Attaching a **finished** game writes it on a finished
  game's seats: the one exception to the life counter's immutability, accepted because it is
  metadata — never a life total or a result — and turning a past game into a league game is the
  feature's point.
- **Byes score a win's points but are not games played.** That keeps `win_rate` an honest
  record of games (a bye can't inflate it) while matching how leagues award them. A member with
  no games has a `null` win rate, never `0` — the life counter's convention.
- **The pairing is a simple, explainable heuristic, not an optimiser.** Swiss is "shuffle, then
  sort by points"; one-on-one rematch avoidance is a bounded depth-first search for a
  rematch-free round nearest the walk order (a 20 000-step budget, then the greedy walk accepting
  a rematch); multiplayer pods ignore rematches entirely — with pods of four, a small playgroup
  re-meets constantly and avoiding it would mostly cost fairness of the points grouping. Byes go
  to the lowest-placed member without one. Pod sizing prefers `ceil(n / pod_size)` balanced pods
  but never a pod two short of the target (5 at a four-player table is one pod of five), and
  never above the life counter's 12 seats. It is drawn by the server from the online table's
  `PlayRng` (fair, OS-seeded, not reproducible — nothing needs to replay a pairing).
- **A finished league is frozen, not immutable.** Finishing stops roster/round/match writes
  (409) so a closed league doesn't drift, but `PATCH status: "active"` reopens it — unlike a life
  game, a league's "result" is derived, so reopening rewrites nothing.
- **MCP tools are a thin layer over the same cores, grouped by what they change.** Twelve
  tools (`mcp/tools/leagues/`), not one per REST route: the hand-paired table and the attached
  game are one `add_league_match` (exactly one of `player_ids` / `game_id`) because to the
  assistant both are "add a table to this round", and finishing / reopening is `update_league`'s
  `status`, as on REST. A player is addressed by its roster id (as the life tools address a
  seat), never by name — names can be renamed mid-conversation and the id is what every answer
  carries. `start_league_match` answers the new game in the life tools' own shape, so the life
  tools take over without a second read; the life answers carry the `league` link back. No
  preview: the cores open their own transaction on the pool (`begin_league_write`), and a
  rolled-back twin of each would be the second copy the preview seam exists to avoid — and every
  league write is cheap to undo by hand (reopen, re-add, delete a table) except deleting a
  league, which says it cannot be undone. The answers are bounded (the latest three rounds or
  one asked for, 100 tables, 100 deck records), because a league can hold 1000 tables of up to
  12 seats. The twelve tools cost ~11.5 KB of the tool list, so `TOOL_LIST_BUDGET_BYTES` went
  from 157 to 169 KiB deliberately, after trimming their confirmation sentences.

## The online table (play)

The second tool beside the life counter: a room of seats playing a **manual** game of Magic
over one WebSocket per tab, with the table itself in `api/src/play/` (pure engine) and the
rooms, seats, decks and socket in `api/src/handlers/tools/play/`. Wire shapes in
`docs/api-contracts.md`, the rules a change must keep in `docs/invariants.md`. The decisions
worth knowing before changing anything:

- **Peer-to-peer (WebRTC / a host-authoritative client) — rejected.** The feature's whole
  value is that a library stays shuffled and a hand stays yours; a peer topology puts the
  authoritative state in somebody's browser, where "the client shouldn't look" is the only
  thing protecting it. So the server holds the table, applies every action, and each client
  knows exactly what it was sent — which is also why the socket tests
  (`security_tests/play_ws.rs`) assert on `hand` / `hand_count` / library ids from the
  outside: a bug that puts an opponent's hand in a patch is not a rendering mistake, it is
  the game being unplayable. The cost is a server round trip per tap. At a four-player
  kitchen-table pace that is invisible, and the client optimises nothing locally (no
  prediction, no rollback) precisely so that "what the server said" is the only state there
  is.
- **A full snapshot per action — rejected; patches, with one version per step.** A
  Commander table is ~400 card instances across four seats, and a snapshot of it is tens of
  kilobytes; sending one per tap would be a megabyte a turn. So `engine::apply` reports a
  `Changes` set and the socket sends only the changed seats, the changed cards and the new
  log lines. That trades a resend for an **ordering** problem, which is answered the cheapest
  way possible: `version` bumps by exactly one per applied action, a client that receives
  anything else asks for a `resync`, and the full snapshot exists only as that fallback (and
  as the opening frame). No acks, no per-client queues, no replay buffer — a gap costs one
  snapshot, and gaps essentially don't happen on a socket that either delivers in order or
  dies.
- **Broadcasting one patch and filtering in the client — rejected, obviously; but filtering
  *per connection under the state lock* is the non-obvious half.** `registry::apply_action`
  holds the table mutex, calls the engine, and then builds a separate `view::patch_for` for
  every open connection before it lets go. It would be cheaper to compute one patch and mask
  it afterwards, but then the masking lives somewhere other than `view.rs` and "who may see
  this" has two implementations. The per-connection loop is O(connections × changed cards)
  with both numbers tiny (six seats, a handful of cards), and the frames it produces go to
  unbounded per-connection channels drained by writer tasks — so the expensive part (a slow
  client's socket) is never done under the lock.
- **Normalised `play_cards` / `play_zones` tables — rejected; the state is one JSON blob.**
  `play_rooms.state` holds the whole `RoomState`, written back by a 2-second sweeper rather
  than by the request path. Normalised, one `Shuffle` would be a hundred row updates and one
  `Draw` a transaction, on the hot path of a live game — and **nothing ever queries a play
  card**: there is no "which rooms contain Sol Ring", no per-card history, no analytics. The
  table is read whole, written whole, and belongs to exactly one process at a time. Same
  call as `booster_sheets`' JSON card list and `cards.token_parts`, and the same acceptance
  of its cost: the blob is rebuilt wholesale on every start, a schema change under a
  persisted table is unreadable rather than half-readable (`room_for` discards it and the
  host starts a new game), and a crash loses at most one sweep — a couple of seconds of a
  manual game, which is less than a dropped connection already costs. The one thing that
  price does **not** cover is a write-back that fails: an idle room is evicted only after it
  has actually been persisted, because dropping a live table in favour of a row minutes stale
  turns "lose two seconds" into "lose the game" — and the same reasoning makes `start`
  install its table only after the `playing` status has reached the row.
- **Placing a position-less card in the client (or the MCP layer) — rejected; the engine
  picks the slot.** A play with no `x`/`y` (the menu's "Play", a double-click, the token
  dialog, and every move an assistant makes over MCP, which never knows where anything is
  drawn) used to land on the board's centre, so an assistant's whole board piled on one spot.
  The fix had three possible homes. The SPA can't serve the assistant, and an MCP-side layout
  would read the table, pick a slot and then apply — a read-then-write that a concurrent move
  can invalidate, and a second layout the browser's plays wouldn't share. So
  `engine::layout` decides inside the action, under the table lock: atomic with the move, one
  layout for every client, pure and pinned by tests. It is a *default*, never a rule — a card
  dragged anywhere stays there and simply takes its slot, and a position given is honoured
  exactly. The geometry is fractions measured against the real board (see the constants'
  comment): rows 0.23 apart overlap on a wide board, which is why the SPA paints lower cards
  over higher ones (in the z-index, never the DOM order, which must not move under a drag) —
  the title bar is the part that has to stay readable — and why an opponent's board (where a
  user watches their assistant play) is a fixed aspect rather than a fixed height. The slot
  pitch is wider than a *tapped* card, because lands are tapped every turn and a tapped card's
  name runs down the edge a nearer neighbour would cover; the price is seven slots a row
  rather than eight. Overflow layers cascade toward the board's middle, and since the two
  middle rows share one gap they get three layers each (the outer rows four) so the cascades
  never interleave into two cards on one spot. The menu's "Take control" sends no position
  for the same grid reason: their slot k is my slot k, so it would land on my own card.
  **Face down goes to
  the creature row** whatever the card is: positions are public, so filing a morph by its real
  type would leak through `x`/`y` exactly what `view.rs` hides — and a face-down permanent *is*
  a 2/2 creature, so that row is also the honest one.
- **Requiring an account to sit down — rejected; a seat is held by a token.** The feature is
  "send your friend a link", and every field between that link and the table is a friend who
  doesn't arrive. So a seat needs only a display name, and the credential is a per-seat token
  (hashed at rest, `X-Play-Seat`) rather than a session. The consequences are deliberate and
  paid for in full: `MaybeUser` had to exist (optional auth that still 401s a *bad* header,
  and 403s an API key); the guest-facing routes needed their own per-IP rate-limit class,
  since there is no user to key a per-user limit on; and the token lives in `localStorage`
  per `(game, code)`, because a guest who refreshes has nothing else to re-derive their seat
  from. Signing in buys exactly two things — the room appears in your list, and you can play
  one of *your* decks — and re-joining as a signed-in player rotates the token rather than
  minting a second seat. Rotation is **not** a kick, and it was tempting to describe it as
  one: a socket authenticates once, at `hello`, so the tab that holds the old token plays on
  until it next reconnects (and then fails `4003`, at which point the SPA re-joins). Making
  rotation close live sockets would mean a reconnect race between two tabs of the same
  player, each re-joining and rotating the other out; the seat is a chair, and the honest
  behaviour is that the device already sitting in it keeps playing until it gets up.
- **A separate lobby DTO — rejected; `RoomSummary` is one shape for REST and the socket.**
  The same room is read three ways (the hub's list, the join page before you have any
  credential, and the `lobby` frames pushed at everyone watching), and they all go through
  one `summary_from`. Two shapes would mean two renderings of "who is at this table" that can
  disagree the moment one of them is updated. `viewer_seat` is the only per-reader field, and
  it is stamped at the edge (per REST caller, per connection) rather than being a second
  payload.
- **Polling the lobby — rejected; it rides the socket that is already open.** Every REST
  write that changes the table ends in a `push_lobby`, so a seat joining or a deck landing
  arrives in the same frame stream the game will later use, on a connection that already
  exists. The by-code poll survives only as the fallback for the seconds before the socket
  connects (and while it is reconnecting), and `usePlayRoomQuery` turns it off while the
  socket is open — one live source at a time, never two racing each other.
- **`Start` as an engine action — rejected; it is a socket frame.** Everything else the
  table does is pure, and the engine is pure because that is what makes it testable against a
  `RoomState` literal. Starting a game is the one step that needs the database: it reads the
  seat rows and the decklists stored on them. Making it an `Action` would have dragged a
  connection handle into the reducer for exactly one arm. So `ClientMessage::Start` is its own
  frame, `ws::handle_start` does the host check and the reads, and `engine::start_game` stays
  a pure `(state, rng, now)` function.
- **`rand` from OS entropy, not the shared SplitMix64 — and that is not an inconsistency.**
  `handlers/shared/rng.rs` is hand-rolled precisely because the goldfish's and the pack
  opener's seeds are **wire contracts**: a shared URL must deal the same hand next year, so
  the stream cannot be allowed to drift with a dependency bump. Nothing about a play table is
  seeded or shareable — a shuffle has to be fair, not reproducible — so `play/rng.rs` wraps
  `StdRng` from OS entropy, isn't persisted, and a hydrated room simply gets a fresh one. The
  test-only `PlayRng::seeded` exists for the engine's own tests, not for the wire.
- **Enforcing Magic's rules — rejected, permanently.** No stack, no priority, no legality
  checks, no "you can't attack with that"; phases are a shared pointer the table walks
  through, not a gate. Two reasons, and the second is the real one. A rules engine is a
  multi-year project whose failure mode is *blocking a legal play* — at which point a table
  of four people is stuck with no way out — where a manual table's failure mode is someone
  noticing and fixing it, exactly as on paper. And the audience for "play your own decks with
  your friends" already knows the rules; what they lack is a shared board. So the log is the
  record (it is the only thing that remembers the die came up 17), the client refuses to
  *offer* actions the server would reject (`menuActionsFor`), and the server validates
  ownership and shape and nothing else.
- **Counters, trackers and designations: recorded, never automated — and four calls in
  particular.** (a) **Player counters are bounded free text, not a vocabulary.** A fixed list
  (it was poison / energy / experience) means a deploy for every mechanic Wizards prints —
  rad, tickets, speed, the Ring's temptation level — and a player who can't track a homebrew
  counter at all. Free text costs a normaliser (one counter whatever the spelling, no control
  characters) and a bound (12 names a seat, 1–24 characters and at most 48 bytes each, so
  the MCP answers' byte caps still have a worst case to pin); `PLAYER_COUNTERS` survives as the SPA's and the assistant's
  suggestions. (b) **A concede leaves the monarch / the initiative unclaimed instead of
  handing it on (CR 724.4 / 725.4).** The rule passes it to the active player — or, when the
  leaving player is the active one, to the next player in turn order. Encoding that is a slice of the rules engine the table refuses to be,
  and it would be wrong whenever the players' turn pointer is (the turn is a shared pointer,
  not a gate). Clearing it, in the concede's own log line, is honest: anyone still in takes it
  with one click. (c) **Commander tax is a per-card field, not a counter.** Every zone change
  clears counters (CR 400.7 — which is what makes suspend work), but the number of casts from
  the command zone belongs to the commander for the whole game; as a counter it would vanish
  the first time the commander died. A field the owner moves is also why it has its own action
  rather than a reserved counter name. It survives a library re-mint (`library::remint` moves
  the whole instance under its fresh id — shuffling a commander into the library must not reset
  its tax), which pairs nothing for anyone: the count is shown only to a viewer who may read
  the card (`view::sees_def`), and such a viewer reads its name anyway. (d) **A no-op is refused, not logged.** "−" at zero used
  to bump the version and write "Alice's poison is now 0" — noise in the one record the table
  keeps, and a patch for nothing. Each refusal says why in its own arm, in the wording the
  life / counter / commander-damage refusals already used ("life is already at its maximum",
  "that counter is already at zero", "it is already day", "you already have the city's
  blessing") — one rule, not one shared string. The SPA disables the buttons that would make
  one, so the refusal only surfaces in a race (two clicks landing on the same total) and shows
  like any other refused action. Not built, by design: the Ring-bearer (a card counter plus the `ring` player counter
  do it) and dungeon progress (a player counter, or a helper card) — both are bookkeeping the
  generic tools already cover.
- **A revealed library top is derived, not a stored visibility flag — and a draw ends a
  one-shot reveal.** `reveal_top` stores only the ids the seat showed (`revealed_top`), and
  `keep_top_revealed` only a boolean; what the table sees is `view::shown_top` — the prefix of
  the library those ids still form, plus the top card under the standing rule — recomputed by
  the view on every read. A flag on the card instance would have to be cleared by every action
  that can move, shuffle or reorder a library (draw, mill, shuffle, mulligan, a card put in from
  another zone, `reorder_top`, `bottom_random`, a sibling session's next action…), and the one
  that forgot would leak an order the table never saw. Derived, a stale id simply stops
  showing; `engine::apply` normalises it away and diffs the shown set before and after every
  action, so the patches stay right without each arm knowing. The one-shot reveal shows an
  *order*, so it follows the peek's rule through the same helpers: a draw clears it like it
  clears a peek (the cards that stay are not "the top 3" any more; re-reveal is one click), a
  mill or playing the top card drops just that card, a reorder makes the order private again,
  and a random bottom hides just the cards it moves (the rest stays shown while it still forms
  the top). The standing rule (Future Sight, Courser) is a property of the seat, not
  of a set of cards, so nothing clears it — the next top card simply shows. A `from_top`
  placement from another zone clears the peek like `top` does: the cards below it moved down,
  so the absolute positions the peek showed no longer hold. And `move_from_library` exists so a
  mill or "exile the top card" never needs a look first: before it, the only door into a
  library card was a peek, so milling meant privately seeing cards the table had not.
- **Card ids are re-minted on randomisation and across a face-down boundary — and only there.** A `CardId` is stable for the
  life of a room, and that is what lets a patch be small and a client keep a map; but an id
  the table has seen names a card, and the library is not the only place one comes from — a
  revealed top goes to everyone whole, a hand card's id is in its owner's map, a graveyard card
  put back into the library keeps the id the whole table knew it by. A shuffle that kept those
  ids would be a shuffle the table could see through: the next draw's `removed` says "that one
  was drawn", a face-down permanent keeps its id. So every action that **randomises** an order
  (`shuffle`, `mulligan`, `bottom_random`) gives the cards it randomises fresh ids
  (`engine::library::remint`), and viewers drop the old ones. It is *not* done on every entry
  into a hidden zone: a known card put on top of a library (or n-th from the top, or on the
  bottom by choice) **is** legitimately known to be there — in paper everyone watched it go
  there, and tracking it until the next shuffle is exactly what a real table does. Re-minting
  there would hide nothing the table is not entitled to, and would cost every patch an
  id swap for no gain. Only the old ids a client may actually hold go into `removed` (the
  seat's shown top, the action's own changed cards) — listing a whole library of ids nobody
  holds would grow every shuffle's patch by the library's size and say nothing.
  The one other place is a **face-down boundary** (`moves::relocate`, through the same
  `engine::Remint` record, one per-viewer rule in `view::patch_for`): a card going face down
  (battlefield or exile) out of a hidden zone, and a face-down card going back into one. There
  the table is *not* entitled to follow the card — a foretold card is one of several in a hand,
  and a face-down exiled card is "a face-down card" to everyone but its looker — so an id kept
  across either crossing would be the leak. A shown top card or a revealed hand card going
  face down keeps its id: the table watched it go. The old id goes only to the viewers who held
  it (`HeldBy`), and a new id is never in `removed` — telling a viewer who can't see the card
  its new id would link the two as surely as keeping the old one.
- **Every card-addressing refusal answers an unseen card like a made-up id — the hand
  included.** The engine used to answer another seat's hand card `not_your_card` (only the
  sideboard got `no_such_card`), on the reasoning that a hand id is one the table already
  knows. It is — every draw puts the drawn ids in everyone else's `removed`, a bounced
  permanent keeps its public id — and that is exactly the problem once a hand card can be
  **re-minted** on its way face down: Bob probes the Alice-hand ids he remembers right after
  her morph, and the one that answers `no_such_card` instead of `not_your_card` is the morph.
  Refusals are free, unlogged and version-neutral, so any door that tells "a card you can't
  see, still there" from "no such card" undoes the re-mint; `take_control` and an `attach`
  target answering `wrong_zone` for an unshown library card did the same for a library card
  exiled face down. So one predicate — `view::knows_of`, the view's own "is it in your view at
  all" — decides `no_such_card` before any zone or ownership answer at every door
  (`table::controlled`, `table::known_card`, `table::tracked_card`; `clone_card` asks the
  stricter `sees_def`). The cost: a client that names a card it can't see learns nothing
  about why — which is the point. A hand card revealed or shown to the actor is in its view,
  so it keeps its old answers.
- **A hidden card's face is turned in silence.** `toggle_face` on an unrevealed hand card or a
  face-down permanent writes no log line and sends the card to nobody who can't read it
  (`Changes::readers_only`): not its id in `removed`, and not the unchanged scrubbed view of a
  face-down permanent either — any id at all would say *which* card was turned. Any line —
  "transformed a card" or a neutral "turned a card over" — would tell the table that hidden
  card is double-faced (the SPA offers the verb only for a card with a back), the very tell
  `toggle_face` refusing a face-down exiled card was added to avoid. The residual tell: the
  version still moves (one version per accepted action is the socket's ordering contract),
  with an otherwise empty patch, so the table can tell *something* private happened — as it
  can for a drag — but not what, nor to which card.
- **Card counters are capped and new names bounded — but never retroactively.** Card counter
  names were 1–24 characters of anything, any number per card, while player counters had a
  cap, a byte bound and no control characters; a 400-card `counter_cards` frame could add a
  new name to every card at once, and every patch resends a changed card's whole map. A card
  now carries at most 12 names (`MAX_CARD_COUNTERS`, the player counters' bound, which the MCP
  answer caps already assumed) and a **new** name obeys the player bounds. A name already on
  a card always moves — a table persisted before the bounds still loads and plays, its
  oversized maps shrinking only as names come off. Names are not normalised (unlike player
  counters): "+1/+1" and "Loyalty" are what a player typed, and folding them would split a
  stored counter from its next step. Tokens got the same treatment: a seat's live tokens are
  capped at `MAX_DECK_CARDS` (400) — no more than the largest deck a seat may bring, so a
  seat's cards on the table are at most double the deck cap — since 20 a frame at the
  socket's rate was otherwise unbounded.
- **A face-down exiled card takes no counters and no casts — refused by who asks, never by
  what it is.** Counters and a commander's cast count are public trackers on public cards;
  a face-down exiled card is public only as an id. Letting its looker count on it would make
  the looker's view differ from the scrub by them (so turning one face down sheds them, and
  they don't come back face up), and every answer `counter` / `commander_cast` could give
  after reading the card — "that card isn't a commander", "already at zero" — is an oracle
  to the seats that may not look (its owner included). So `table::tracked_card` refuses it
  first, `wrong_zone` to the seats it answers to and `not_your_card` to the rest — a function
  of public facts (`owner`, `visible_to`) alone. A foretold commander's tax is still the
  owner's to record: turn it face up (or move it) first. Its `commander_casts` stay on the
  instance throughout — the scrub zeroes them, re-mints carry them.
- **A per-connection token bucket, not the shared limiter — and it meters frames, not
  actions.** The per-IP and per-user middlewares are request middlewares; after the upgrade
  the socket is outside both of them, and one tab could otherwise drive the room's mutex at
  wire speed. `governor` keyed by IP would be wrong here anyway — four players behind one
  household NAT are one key, and the thing being limited is a *connection*, which dies with
  its bucket. So `ws.rs` carries its own: 20 frames/second sustained, burst 40 (a flurry of
  taps in a combat step is legitimate), an explicit `too_fast` error rather than a silent
  drop, and a close at 200 consecutive refusals, because a client that ignores the answer 200
  times is not a client. Metering only `action` — the obvious reading of "limit what changes
  the table" — is the wrong one: the *cheapest* frame to send is `resync`, whose answer is the
  entire table, so an unmetered `resync` is an amplifier pointed at the server by anyone who
  can open a socket. Hence every frame costs a token, a snapshot request costs an additional
  two-second cooldown, and the upgrade caps a message at 64 KiB rather than letting
  tungstenite's 64 MiB default stand behind a connection no HTTP limiter can see.
- **Moving many cards is one action, not N frames — and the bound is the deck cap.**
  "Discard my hand", "exile my graveyard", "put these back on my library" were N `move_card`
  frames. Against the bucket above that is throttled (a 60-card graveyard is a second and a
  half of `too_fast` past the burst), but the real cost is atomicity: N frames are N versions
  and N log lines every other player watches scroll past, and a refusal or a dropped socket
  half-way leaves half a gesture applied. So `move_cards` / `tap_cards` / `counter_cards` are
  one `Action`: validate every id, then mutate, one version, one log line — and never a second
  implementation: each card is checked by its single twin's own check and changed by its own
  body (`moves::check_move` then `relocate`; `on_own_battlefield` then `set_counter`), so a rule
  fixed for one card — the sideboard's `may_enter`, a `from_top` bound — is fixed for the batch.
  The log line names the cards only when every one may be named and there are at most six,
  else a count — one hidden card makes the whole line a count, because naming the others would
  identify it by elimination. The bound, 400 (`MAX_BATCH_CARDS`), is `MAX_DECK_CARDS`: any one
  zone of a seat's own deck fits in a single atomic action, and a battlefield swollen past it
  by tokens — the one zone that can — is chunked by the client, losing only atomicity across
  chunks. 400 ids is ~4.4 KB, so the 64 KiB frame cap never decides it, and the engine's work
  is linear per card (the auto-layout's scan is bounded by the seat's battlefield). Batch moves
  take no `x`/`y`: the auto-layout places arrivals one at a time, so a batch never stacks
  cards — one drop point for 40 cards would. **`redraw_hand` is its own action** rather than
  `move_cards` (hand → library) + `shuffle` + `draw`: three frames would be three versions,
  three log lines (the first a list of what went back), and refusable half-way; and it is not a
  `mulligan` with another number either, because the log is the record and "mulliganed to 7"
  misdescribes a wheel. It shares `mulligan`'s body (`hand_into_library_and_draw`) and only
  words the line differently (and so re-mints the library exactly as a mulligan does).
  **What a batch leaves out, and why.** No `face`: a list of mixed cards has no one "back face"
  to name (a single-faced card has none), so every arrival enters on its front and the one-card
  `move_card` keeps the choice. **No-ops follow the single action** rather than one blanket
  rule: `tap` does not refuse an already-tapped card, so `tap_cards` doesn't either; `counter`
  refuses a step that would change nothing (so the log never records a change that didn't
  happen), so `counter_cards` skips those cards — "remove a +1/+1 counter from each of these"
  must not fail because one of them has none — and is refused with `counter`'s own message only
  when no card would change, which is also what keeps a batch of one identical to its twin.
  **A re-mint mid-batch changes nothing about the rule.** A card going face down out of a
  hidden zone (or back into one) is re-keyed by its own `relocate`, so a batch's ids can change
  while it runs; validating every card against the pre-state is still sound because a re-mint
  touches only the card being moved, and the batch tracks each card's id after its move rather
  than re-reading the list — so face-down exile in a batch is `move_card`'s one rule, not a
  second one.
  **Two batches, deliberately different.** The MCP `play_action`'s `actions` is up to 20
  *actions* in a row (each its own version and log line, stopping at the first refusal: a turn
  as a sequence of moves the table watches happen); `move_cards` & co. are one action over many
  cards (one version, one line, all or nothing: one gesture). Either may hold the other's unit —
  a `move_cards` is a valid step of `actions` — and neither replaces the other.
- **Showing a hand to one seat is a per-card flag in the state, not a one-off `peek` routed
  to that seat.** Gitaxian Probe, Peek, "target opponent looks at your hand" — the obvious
  build is the library's: answer the action with a private frame for the *target* seat. But a
  `peek` goes to the socket that asked; the registry has no way to route a frame to another
  seat's sockets, a seat with no live socket (reconnecting, or an assistant seat over MCP,
  which never has one) would simply never receive it, and a one-off frame is gone on the next
  `resync`. So the grant lives where everything else visible lives — `CardInstance::shown_to`,
  in the persisted state — and `view.rs` filters it like `revealed`: the same rule then holds
  for snapshots, patches, reconnects and the assistant seat's `snapshot_for` alike, with no
  second delivery path and no second idea of "who may see this". It is per card and ends where
  `revealed` ends (`table::conceal`, on leaving the hand), so it can never cover a later draw.
  And **revealing a whole hand is one action (`reveal_hand`), not N `reveal`s**: N actions
  would be N versions and N log lines, observably non-atomic in between, and a big hand would
  run straight into the socket's 20/s bucket above.
- **A hand card keeps its id while it is only revealed or shown — what still tracks an id,
  and what no longer does.** The re-mint above covers randomisation and the face-down
  boundary; everything else keeps its id. So a viewer who has seen a card once — on the
  battlefield, in a graveyard, revealed, revealed with its hand, or shown to it — can still
  follow it: a card it saw that goes back to its owner's hand or on top of the library (by
  choice, not shuffled) shows up in its patch's `removed` under the same id, a draw of it
  later does too, and a public or revealed card turned face down keeps its id (the table
  watched it go). What no longer tracks: any randomised library (a shuffle, a mulligan — so a
  shown or revealed hand card mulliganed away can't be followed, and the old ids go to every
  viewer alike, shown or not, since each saw them drawn — and `bottom_random`'s cards), any
  hidden card going face down (a foretold card out of an unrevealed hand — one shown to
  particular seats included: their old id reaches those seats and the owner, never anyone
  else, `Changes::private_to` widening `Remint::held_by`), and a face-down card going back
  into hiding. A reveal or a show is never carried across a re-mint: `table::conceal` clears
  `revealed`/`shown_to` on every move out of the hand before `library::rekey` moves the
  instance, so a new id starts unrevealed and unshown, and a face-down exiled card coming back
  to hand does not regain an old show (nor does its `visible_to` reach the hand —
  `relocate` clears it). The show's own ids never reach an uninvolved viewer
  (`Changes::private_to` — a `show_hand`, or a concede ending one), since naming them would say
  *which* cards were shown. Re-keying on every entry into a hidden zone (a hand card put on
  top of the library) stays undone for the reason above: the table is entitled to know it is
  there.
- **`has_image` on the card definition, rather than letting the image 404.** A table renders
  a hundred thumbnails through the catalog image proxy, and a printing the catalog has no art
  for would be a hundred failed requests and a hundred broken frames. So the flag is resolved
  once, when the deck is loaded, and travels with the definition: no `card_id` or no
  `has_image` means the card renders as a **text card** — name, type line, mana cost, P/T —
  which is the same rendering an ad-hoc token typed in at the table gets, and is legible
  rather than empty. It is one bool on a `CardDef` instead of a per-card probe at render
  time, which is the only shape that works when the same card is drawn in four browsers.
- **An AI opponent is a seat, not a mode.** Playing against your assistant (§ MCP server)
  adds no engine rule and no special case at the table: the assistant holds an ordinary seat
  (flagged `is_assistant` for the badge), its moves are `Action`s through the same choke point,
  and its reads are the same per-viewer view a socket gets. The alternative — an "AI seat" the
  server drives itself — would put a model inside the server and make the engine's hidden
  information a prompt away from the opponent; keeping the assistant on the far side of the
  same view every player gets is what keeps "the table never shows it your hand or a library's
  order" a property of `view.rs` rather than a promise.
- **The decks in play are sealed away from the table — by the dispatch, not by asking.** The
  assistant plays with the user's own credential, which reads the user's decks; the user's seat
  shows its `deck_name`, so without a guard the assistant could find the list the user is
  playing and subtract what is visible to learn the *multiset* of their hand + library. An
  earlier version only asked the model not to look; the seal (`mcp::seal`, rule in
  `handlers::tools::play::seal`) makes it a property of the server. Why each part is shaped as
  it is:
  - **One seam, resolved once per call.** A per-tool `if` would be forgotten by the next deck
    tool. Instead `server.rs` resolves a `DeckSeal` for every MCP call (an index seek that
    finds nothing for almost every account — the cost every call pays) and the dispatch
    refuses any call whose arguments name a sealed deck under a `DECK_ARGUMENTS` key *before*
    the tool runs. Every deck tool already addresses its deck by `deck_id` / `other_deck_id`
    / `deck_ids` (snapshots beside their deck), so a new one is covered for free, and a schema
    walk fails on a new deck-ish argument name. What the argument guard can't see — a deck
    read without being named — is the short, test-classified list of listings and folds.
  - **Writes are refused too, not only reads.** Most deck writes echo the deck back (resulting
    counts, a restore's gains and losses, a deleted section's cards); sorting echoing writes
    from silent ones is a per-tool judgement a future change would get wrong. Refusing every
    call that names the deck is one rule, and editing the deck you are playing against
    mid-game is not a request worth keeping. The life tools and `load_play_deck` (a mirror
    match) fall under the same rule.
  - **Listings redact; folds refuse.** `list_decks` must keep working in the lobby (it is how
    the assistant picks its own deck), so a sealed row becomes a header (`ListedDeck::InPlay`:
    name, format, visibility, no counts, colours, commanders, value or description).
    `find_decks_with_card` is per-deck, so it simply leaves the sealed deck out — and lists it
    in `not_searched` *whatever the card*, so neither its absence nor the field says anything
    about its contents. The shortfall folds (`get_needed_cards` / `get_buy_list` from the
    decks, `get_shared_cards` over all decks or a folder) mix every deck into one answer (a
    scoped deck's `sum` share is computed against all of them, and each row names the decks
    that want it), so excluding one cleanly would mean threading the seal through the REST
    cores; refusing them for the length of a game is sound and costs little. Explicit
    `deck_ids` that leave the sealed deck out still answer.
  - **From the lobby, not from Start.** The user picks their deck in the lobby; a seal that
    began at Start would leave the assistant a window to read it just before.
  - **By deck id, whoever owns it.** Sealing every deck loaded at another seat (not only the
    caller's) costs nothing extra and also covers another player's *public* deck, which the
    caller could otherwise read by `handle`.
  - **It must lift, so it is bounded.** Finishing the game (the live table's status, so it
    lifts at once), closing the room, the assistant seat leaving, or the deck leaving the seat
    all lift it. A room abandoned mid-game is still `playing` forever and a non-host can't
    close it, so a seal that only those events lifted could hold a deck forever: the seal
    ignores a room idle for 12 h (`SEAL_IDLE_LIMIT`, on `play_rooms.updated_at`, which every
    write and every sweep of a changed table bumps). A game paused overnight unseals and
    re-seals at its next move — acceptable for a casual table; the host can always close the
    room.
  - **Leaving is not a way round it: a lobby tombstone.** Without one, the assistant could
    `leave_play_room`, read the deck in the user's seat, and join again — all before Start.
    So the MCP leave writes a row (`play_assistant_tombstones`, one per room and account,
    written *before* the seat goes) that seals the room's other decks for that account while
    the room is still a lobby. A separate small table rather than a flag on the seat (which
    is deleted) or on the room (which can hold several accounts' assistants), with an FK
    cascade so closing the room takes it. It ends where there is nothing left to protect: a
    game started without the assistant can't be joined, so a tombstone seals only a lobby. A
    human removing the assistant (a host's kick, the account's own seat leaving) is the
    human's decision and leaves none.
  - **An assistant out of the game is released.** In a duel, conceding finishes the game; in a
    bigger one the humans play on and the assistant has nothing left to gain, so a seat that is
    `out` in the live table lifts the seal. It is read under the table lock (the same read as
    "finished"); a room not in memory is judged by its row and stays sealed — parsing a
    persisted table on every MCP call was not worth it, and any `get_play_table` brings the
    room back into memory, after which the next call is lifted.
  - **MCP only.** The block is about the assistant, not the user: REST and the SPA (session
    or API key) read the deck as ever. Any credential *at* `/api/mcp` — an OAuth token or a
    `tcgl_` key — is sealed alike, because that is the assistant's door.
  - **What it can't seal, stated, not hidden.** A precon (public data — the same list is one
    `get_precon` away for anyone) and a pasted list (no deck to name) aren't account decks;
    `join_play_room`'s and `get_play_table`'s descriptions ask the assistant not to look a
    precon up mid-game, the one place the old
    request-to-the-model survives. A copy made earlier, the same list elsewhere (an Archidekt
    link) and anything the assistant read before the seal began aren't the sealed deck either.
- **Cards that start outside the deck: a companion in the command zone, a sideboard as a
  hidden zone.** Wishes, Lessons, companions and every "from outside the game" card need the
  cards a player brought beside the deck to be *at* the table; skipping them at load (as before)
  made those cards impossible. The shape of it:
  - **The companion sits in the command zone in every format, *not* flagged as a commander.**
    A companion is public and played from outside the game, and the command zone already exists
    in every format and is already public — a new public zone would have bought nothing but a
    second place the UI has to render. It carries its own flag (`is_companion`) rather than
    `is_commander`, because a commander means commander damage, the lobby's `commanders` and
    the tax a player tracks; a companion is none of those. The cost: a constructed table's
    command zone is no longer always empty.
  - **The sideboard is a zone of its own, hidden like a hand but never revealed.** Its owner
    sees it whole (no peek — "move a card out" is plain `MoveCard`); everyone else, an
    assistant seat included, sees only `sideboard_count`, as across a real table. Another
    seat's sideboard id is `NoSuchCard` to every action, *before* any zone answer — as is
    another seat's unrevealed hand id (the hand used to answer `NotYourCard`; see "Every
    card-addressing refusal answers an unseen card like a made-up id" above). Only an owned, non-token card may go in, so a borrowed permanent goes home
    and a token is never parked outside the game.
  - **The cap counts everything a seat brings** (deck, command zone, companion, sideboard):
    `MAX_DECK_CARDS` bounds the memory and the snapshot a seat puts on the table, and a
    sideboard is on the table. A 400-card cap leaves any real list room. A list that is *only*
    a sideboard still has "no cards to play with".
  - **A sideboard or companion name is now resolved, and an unknown one fails the load**
    (it used to be skipped like the maybeboard). Sitting down without the Wish target you
    meant to fetch is the same failure as sitting down with 97 cards. The maybeboard keeps its
    old rule: never resolved, never an error.
  - **A precon has no companion.** MTGJSON's decks have a `sideBoard` but no companion board,
    so a precon's `side` board becomes its sideboard and nothing is guessed into the command
    zone; a user who wants one copies the precon into a deck and adds a Companion section.
  - **No migration.** Both new `CardDef` flags and `SeatState.sideboard` are
    `#[serde(default)]`: a seat's stored list and a persisted table from before load as "all
    deck" and "empty sideboard". `deck_zone` is left as it is (the deck analysis rightly files a
    companion beside the sideboard); the table asks `is_companion_section_name` on top of it.
