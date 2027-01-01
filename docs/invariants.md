# Don't break these — load-bearing invariants

The full statement of every invariant the always-loaded `AGENTS.md` lists in one line
each: what the rule is, which seams enforce it, and the couplings a change has to keep in
step. Read the section for the area you are touching **before** changing it; the *why*
behind each rule is [`tradeoffs.md`](./tradeoffs.md) and the exact wire shapes are
[`api-contracts.md`](./api-contracts.md). Learned a new one? Add it here, under its area,
and add the one-line summary to `AGENTS.md`.

## Auth, email, API keys and rate limiting

- Auth answers **generically** (register/resend/forgot reveal nothing; login's
  dummy-hash verify on unknown users is timing equalization, not dead code).
  Password rules are validated **before** an email token is consumed. A missing/bad
  CAPTCHA token is deliberately **400** (never 401/403).
- No email provider configured = the local email dev bypass (register returns the
  completion token; login skips the verified gate). A provider is either
  `RESEND_API_KEY` or the Cloudflare Email Service pair (`CLOUDFLARE_EMAIL_API_TOKEN`
  + `CLOUDFLARE_ACCOUNT_ID`); configure exactly one (Resend wins if both are set).
  Internet-facing configurations refuse to enable signups without a provider, a
  non-default `EMAIL_FROM`, and Turnstile; keep those bypasses local only.
- **API-key scope is enforced by extractor choice, not HTTP method:** reads take
  `AuthUser` (session JWT, any `tcgl_` key, or an API-audience `tcgo_` OAuth token), writes
  take `WritableUser` (read-only key / `read` grant = **403**), key management
  (`/api/auth/api-keys`) and every other session-only route take `SessionUser` (JWT
  only — neither a key nor an OAuth token can mint/list/revoke keys or approve consents).
  Those two refusals are `AppError::CredentialRefused`, whose body adds a stable `code`
  (`read_only_credential` / `session_required`) beside the unchanged message — clients
  branch on it, so the strings are a wire contract (as are a refused refresh's, below); an
  error without a documented code keeps the plain `{"error"}` body. A bad/expired/revoked key or token is **401**. Keep the per-user rate limiter aware of
  both delegated labels (`ratelimit/per_user.rs` resolves `tcgl_` and — when OAuth is on —
  `tcgo_` → user, stashing the outcome for the consumer: the live pre-resolution, or an
  `UnresolvedDelegated` marker for a definitive miss, so a junk delegated bearer costs one
  lookup, not two — a lookup *error* stashes nothing) or delegated traffic bypasses the
  quota; a user's session, keys and OAuth tokens share one bucket. Parsing the bearer and
  consuming that stash is **one seam**, `auth/bearer.rs` (`bearer_token`,
  `authenticate_delegated`), shared by the limiter, `resolve_principal` and the MCP
  middleware — never re-implement either. Store only the SHA-256 hash; the plaintext is
  shown **once**. Key creation (`auth::api_key::issue_for_session`) takes the reset's
  per-user lock (`auth::refresh::lock_user_session_state`) and re-checks the session
  generation under it before the cap count and the insert — like refresh issuance and the
  OAuth code exchange — so a key minted while a password reset commits never outlives it
  (a key carries no generation of its own).
- **Deleting an account empties every per-user table, in one transaction, or does nothing.**
  `POST /api/auth/account/delete` (`handlers/account/`) is `SessionUser` with the current
  password in the body, so no API key, OAuth grant or device token can reach it — which is why
  neither `oauthConsent.ts` nor the MCP tool list mentions it, and why it must never move to
  `WritableUser` or become an MCP tool. A wrong password is **403**, never 401 (a 401 would make
  the SPA refresh and resubmit it). It asks for no CAPTCHA; guesses are bounded by the per-IP
  `Login` class (one budget with login) **and** the per-user `Credential` class (5/min).
  - **The sweep is explicit** (`handlers/account/sweep.rs`): every table is deleted by name,
    never left to a cascade — the play tables have no foreign key to `users`. **A new per-user
    table must be added there.** `sweep_tests` reads the migrated schema, seeds every table
    that names an account or hangs off one by a foreign key (a row that names the account under
    a parent it must have gets somebody else's, so only its own column can lead to it), runs the
    sweep with foreign keys off, and fails on a leftover; every other table must be listed in
    its `SHARED_TABLES` with a reason. A child of a user-owned row should therefore declare its
    foreign key.
  - **The account row first, and stronger than the reset's lock.** Its first statement locks
    the `users` row — on Postgres `SELECT … FOR UPDATE`, which excludes both the holders of the
    reset's lock (`auth::refresh::lock_user_session_state`) and every insert whose foreign key
    points at `users`; on SQLite the reset's own no-op `UPDATE`, i.e. the writer lock — and the
    generation the request was authorized under is judged on that row. So an insert in flight
    (an import, say) commits first and is swept, and none can follow. Every later row lock is
    waited for only 250 ms on Postgres (`lock_timeout`): some writers hold a container or a
    holding and *then* insert a row that needs the account row, so the deletion backs off
    (rolls back) and starts again rather than deadlock with them; after 60 s of that it answers
    503 with nothing deleted (`sweep.rs` module docs;
    `integration_pg::account_deletion_never_deadlocks_a_writer_on_pg`). A transaction that
    takes the reset's lock must take it **before** inserting any row that references `users`,
    or it would deadlock with a deletion waiting on that row.
  - **What it ends.** Everything a reset
    revokes is removed outright (refresh tokens, API keys, OAuth grants / codes / tokens, every
    kind of paired device with its pairings and its kind's own rows — print jobs, remembered
    `change_id`s and print proposals, a card display's state), plus CLI codes and emailed tokens; an
    access JWT dies because its user is gone, and ids are never reused (`AUTOINCREMENT` / a
    Postgres sequence), so an old JWT can't resolve to a later account. Writers that take the
    lock find no row and answer **401**. A writer of a per-user table **without** a foreign key
    to `users` must take it too (`auth::refresh::require_live_account` — opening a play room,
    both seat joins, the deck-seal tombstone); one with a foreign key waits at it, and is
    refused by it once the `users` row is gone.
  - **A spoken print still being worked out is not stopped**, by this or by a reset. It only reads,
    ends within the assistant's 45 s, and finds no device to remember a proposal for (**401**) and
    no printer to queue on: both writes lock the device row first (`life_devices/proposals.rs`).
  - **It runs to the end without its caller.** The transaction and what follows it are one
    spawned task the handler awaits (`account::remove`), so a client that disconnects can't
    cancel the work between the commit and the last of it.
  - **After the commit:** device long polls are woken, hosted play tables close and seats at
    other tables are given up (§ Tools: the online table), a receipt is emailed (fail-open, no
    link) and the refresh cookie is cleared as logout clears it.
- **Credentialed CORS is the Vite dev origin's alone.** `router::cors_layer` sends
  `Access-Control-Allow-Credentials` for `http://localhost:5173` and never for a
  `CORS_ALLOWED_ORIGINS` entry: those (the packaged app's webview origins) are shared with other
  apps and local pages, and that header is all that would let one read `/api/auth/refresh`'s
  answer with the visitor's cookie. The entries are exact bare origins (`*` and `null` refuse to
  boot), cover only `/api/` minus the MCP and OAuth client endpoints
  (`router::open_to_app_origins`), and unset leaves every header exactly as it was. Pinned by
  `security_tests::cors`; why: `docs/tradeoffs.md` § Cross-origin access.
- **App sign-in: a refresh token is in a cookie or in a body, never moved between them.** The
  packaged app signs in through `/cli-login` like the CLI, with a callback instead of a loopback
  listener, only when `APP_AUTH_REDIRECT_URIS` is set (`Config::app_sign_in_enabled`; unset = the
  behaviour before it existed).
  - **The callback is an exact allowlist entry, checked by the server.** `auth/app_redirect.rs`
    validates entries at boot (reverse-DNS scheme, or an https link off `PUBLIC_SITE_URL`'s
    host); `cli_authorize` refuses any other `redirect_uri` with a 422 (never ignores one, so a
    code can't leave for an unchecked target) and stores it on the code; `consume_code` wants the
    same string back and spends the code on a mismatch, after the verifier check, which spends
    nothing. The exchange re-checks the live list. A code with no `redirect_uri` is the CLI's.
  - **Only a bound code answers `refresh_token` in a body**, and then sets no cookie.
    `handlers/app_session.rs` is the only code that puts one in a body and touches no cookie; the
    cookie path never does. The cookie is `HttpOnly` so page JavaScript can't read the token — an
    endpoint that echoed it would undo that. Don't add a cookie → body (or body → cookie) route.
  - **Body mode is decided by `auth/body_token.rs`**: a JSON body naming `refresh_token` wins and
    the cookie is left alone, whatever the token is worth. The extractor never rejects — the SPA's
    own refresh is an empty body labelled `application/json`. Both modes use `auth::refresh`'s one
    `rotate` / `revoke_one`.
  - **A refused refresh carries a `code`** (`error::RefreshRefusal`: `refresh_missing`,
    `refresh_invalid`, `refresh_superseded`), in both modes, beside the unchanged message.
    Installed apps branch on it and can't be updated in step with the server, so a string is
    never renamed or given another meaning. The superseded message is matched too, by the SPA.
  - **The page** (`CliLoginView.vue`) navigates only to `loopbackRedirectUri` or
    `appCallbackRedirectUri` (exact match with `/api/config`'s list), only after a click, and
    never shows the link's own `name` for the app.

  Pinned by `security_tests::app_sign_in` and `CliLoginView.spec.ts`; why: `docs/tradeoffs.md`
  § App sign-in.
- Rate limiting **fails open** (Redis outage, unresolvable IP); CAPTCHA fails
  **closed**. `TRUST_PROXY_HEADERS=true` only behind a proxy that overwrites
  `X-Forwarded-For` (else clients spoof their IP).
- **A stricter per-user class charged in-process goes through the limiter's own check.**
  The per-user class is picked from the request path (`UserRoute::from_path`), so work done
  behind a General-class path — the one `/api/mcp` route — that a REST route would do under
  `Analytics` or `Import` charges that class itself through
  `ratelimit::charge_user_class(state, StricterClass::{Analytics, Import}, user_id)`. It and
  the `user_rate_limit` middleware share one private `charge` (`ratelimit/per_user.rs`), so
  the same `RATE_LIMIT_ENABLED` switch, the same `rl:user:<class>:<uid>` buckets and quotas
  (Analytics 30/min, Import 10/min) and the same Redis fail-open apply, and the in-process
  caller and the REST routes drain **one** budget both ways. `StricterClass` has no General
  variant: the middleware has already charged General for the request, so the seam can never
  charge it twice. The charge comes after the argument-shape checks (which read nothing) and
  **before** any DB read or write; an `Err(retry_after)` means refuse the work — nothing
  computed or written. Couplings: a new MCP tool (or other in-process caller) that does the
  work of an `Analytics` / `Import` REST route must charge that class; a new stricter class
  that such a caller needs is a new `StricterClass` variant, never a General charge.

## Request logging

- **The slow-request line names a route, never a request.** `slow_requests.rs` logs one WARN
  line when a request takes at least `SLOW_REQUEST_MS` to its response headers: the method,
  axum's `MatchedPath` **template**, the status (absent, with `aborted=true`, when the client
  went away first) and `elapsed_ms`. Never add the raw path, the query string, a header, a
  user, a handle, an IP or an id. A request that matched no route (a page document, a static
  file, a 404) is `(unmatched)`, and a non-standard method is `OTHER`: both would otherwise be
  the client's own text. The layer sits **outside** `TraceLayer` in `build_router`, because
  that layer's span carries the raw URI and would put it on the line whenever `RUST_LOG`
  enables the span.
- **A new route that holds its request open by design joins `HELD_OPEN_ROUTES`**: today the
  three device long polls (printer jobs, a life counter's game, a card display's state),
  `/api/mcp` and the play socket. Left out of the list, it logs a line per idle poll.
  `security_tests::slow_requests` fails when an entry no longer names a route the real router
  matches, so a renamed route takes its entry with it. A route that is merely slow (an
  upstream model call, an import) stays logged.

## The packaged mobile app

The app is the SPA in a Capacitor shell ([`mobile-app.md`](./mobile-app.md)). The server's half of
its sign-in is under [Auth](#auth-email-api-keys-and-rate-limiting).

- **App-only code stays out of the website.** It lives in `web/src/native/`, and everything outside
  that directory reaches it through `native/load.ts`, whose imports a website build drops. Call
  them only behind `isNativeApp()` (`lib/platform.ts`), which needs the `app` build mode as well as
  the native shell: a page or an extension that defines `window.Capacitor` on the site changes
  nothing. A Capacitor plugin imported anywhere else ends up in the website's bundle.
- **`credentials: 'omit'` on every request in the app** (`credentialsMode` in `lib/api/client.ts`,
  whatever the caller asked for). The app's origins never get `Access-Control-Allow-Credentials`,
  so any other mode fails outright. A new `fetch` outside that file must do the same. The website
  keeps `'include'`.
- **The refresh token is in the Keychain / Keystore and nowhere else** (`native/secureValue.ts`) —
  not `localStorage`, IndexedDB or `@capacitor/preferences`. It never leaves `native/session.ts`;
  the auth store gets the access token and the user. The pending sign-in's verifier is kept the
  same way. Android's backup is off, since a restored copy couldn't be decrypted. "Nowhere else"
  includes logs: `loggingBehavior: 'none'` in `capacitor.config.ts` stays, because Capacitor's
  default prints every plugin result, a read of the token included, in debug builds.
- **Rotation is one at a time, and stored first.** `refreshStoredSession`, `openStoredSession` and
  `endStoredSession` are called only from inside `stores/auth.ts`'s session queue. The new token is
  written before the answer is used, and one that can't be written is revoked, not used. A token
  already sent once is never sent again after a `superseded`.
- **Only two answers end a session:** a `401` with code `refresh_invalid`, and one with
  `refresh_superseded` when nothing newer is stored. `refresh_missing` means the server has app
  sign-in off. That one, a `401` with no code or an unknown one, every other status and every
  network failure keep the token: never clear it on an answer the app can't classify. Branch on
  `REFRESH_REFUSED` (`lib/api/appSession.ts`), never on the message. Storage that can't be read
  keeps it too: the iOS plugin answers a failed read with the same `null` as a missing item, so
  `secureValue` checks that the Keychain works before it believes one. A failed code exchange
  leaves an earlier stored session recoverable (`hasStoredSession`).
- **Signing out clears secure storage**, even offline: the token is removed before the server is
  told. A completed account deletion signs out the same way; a refused or failed one (its `503`
  included) leaves the session alone.
- **A callback counts only while a sign-in is pending, with that sign-in's `state`**, and once.
  Anything may open the app's scheme. Reopening the browser reuses the pending sign-in: a new
  `state` would break the link already emailed to somebody signing up.
- **Something hand-written that covers the page must be known to the back button** (`OVERLAYS` in
  `native/backButton.ts`), or back leaves the page under it. reka's dialogs and menus already are,
  the phone's drawer and the icon rail's full menu included; the play table's pinned card is
  (`data-play-preview="pinned"`). It must close on Escape.
- **No `.gz` file in the app's assets.** Android's build unpacks them and drops the extension, so
  the app would request a file that isn't there. `tesseractAssets()` in `vite.config.ts` ships the
  scanner's language model unpacked for the app, and `lib/scan/setLineReader.ts` asks for it that way.

## OAuth authorization server

The OAuth 2.1 server that hosted MCP clients and the command-line client use
(`OAUTH_ENABLED`, implied by `MCP_ENABLED`, both off by default; domain `api/src/oauth/`,
handlers `api/src/handlers/oauth/`, wire shapes in
[`api-contracts.md`](./api-contracts.md#oauth-authorization-server)).

- **Off means absent; one gate.** The authorization server is on iff
  `Config::oauth_enabled()` (`OAUTH_ENABLED || MCP_ENABLED`) — never read the raw
  `oauth_explicitly_enabled` field to gate anything. Off, none of its routes is registered
  (all 404 — the `mirror` group's conditional-registration precedent) and a `tcgo_` bearer
  is a plain **401** with no DB lookup (in `resolve_principal` and the per-user limiter).
  `MCP_ENABLED` gates only MCP-specific pieces: the MCP resource's two discovery documents
  and the MCP resource as an authorization target. The routes still need
  `INTENTIONALLY_UNDOCUMENTED` entries (the OpenAPI drift test regex-scans `router.rs`).
- **A token is bound to the resource its grant was approved for, and rejected at the
  other.** Two audiences (`oauth::OAuthAudience`): `Mcp` = `{PUBLIC_SITE_URL}/api/mcp`
  (a target only with `MCP_ENABLED`) and `Api` = `{PUBLIC_SITE_URL}/api`.
  `OAuthAudience::from_requested` is the one mapping from a requested `resource`
  (absent → `Mcp` when `MCP_ENABLED`, else `Api`; anything else → `invalid_target`); codes
  and grants store the canonical URL and `OAuthAudience::of_stored` reads it back by path.
  Every consumer names its audience: `oauth::resolve_access_token(db, token, audience)`, or
  — reusing the per-user limiter's stash — `PreresolvedOAuthToken::authenticate(db,
  audience)`, the only way a pre-resolution becomes a principal (so a stashed MCP token is
  still refused on REST). The REST extractors use `OAuthAudience::Api`; the MCP endpoint
  must use `OAuthAudience::Mcp`. A wrong-audience token is the same generic **401** as an
  unknown one. Token and refresh requests that name a `resource` must match the
  code's/grant's (`invalid_target`). Prefixes (`tcgc_` client id, `tcgo_` access, `tcgr_`
  refresh) must never start with `tcgl_`, the API-key label.
- **On REST routes an OAuth token is a delegated credential with API-key semantics.**
  `resolve_principal` turns an API-audience token into `AuthMethod::OAuth(scope)` (its own
  variant, never `ApiKey`, so messages and future rules can tell them apart): `AuthUser`
  accepts it, `WritableUser` needs a `read write` grant (`read` = **403** naming the fix),
  `SessionUser` and `MaybeUser` refuse it (**403**) — so a token can never manage API keys,
  approve a consent, list/revoke grants, touch alert channels or take a play seat on REST (the
  MCP play tools seat an *assistant seat* of the account's own, never by a REST route — § Tools:
  the online table). Any new
  `match` on `AuthMethod` must decide the `OAuth` arm deliberately.
- **The consent wording covers everything the grant can do.** The consent page's text for
  each resource kind (`web/src/lib/oauthConsent.ts` `OAUTH_ACCESS_DESCRIPTIONS`) is the
  user's informed consent, so it must describe every power the token gets: for `mcp`, what
  the one hundred and five (or, with printers on, one hundred and eleven) MCP tools can read and write (read — the collection and wish list, cards and
  sealed products both, with their analytics and value history and how much of each precon the
  collection already holds, exports of them and of any
  deck, the status of an import, the user's decks, deck folders, deck snapshots (saved
  versions), deck analysis, comparisons, needed cards and buy lists, the user's binders (their
  cards, gaps — reserved empty pockets — and which binder holds a card), the user's username, handle and display currency (never the
  email), what the user shares publicly, other players' **public**
  profiles, lists and decks by handle (and their analysis), the card catalog (full card
  detail, sets, its keyword glossary, Comprehensive Rules and release calendar, the format / product-type /
  precon-type vocabularies and data freshness included), precons and sealed
  products with their price history and expected value, the life counter's tracked games and
  per-deck win/loss records, the user's leagues (roster, standings, tables, per-deck records),
  the online play tables the user seated their assistant at — at
  the table only what the assistant's own seat may see, and while it sits at a table that has
  not finished, no deck loaded at another seat there (the deck seal, § MCP server) — and the
  user's price alerts with whether a notification channel
  is on — never the channel itself; write — collection / wish-list card and sealed-product
  counts, importing into the collection (replace mode included, which deletes every card the
  import lacks) and importing decks, adding every card of one of the user's decks, someone's
  public deck or a precon to the collection, creating, copying, editing and deleting decks,
  their cards, sections and printings, taking, **restoring (overwriting a deck's cards and
  sections)** and deleting deck snapshots, creating, renaming and deleting deck folders and moving
  decks between them, filling a binder's gaps from the collection and adding a binder's gaps
  to the wish list, **making the collection, wish list or a deck public or private**,
  starting, updating, finishing and deleting life-counter games and adding, editing, removing
  and reordering their players, creating, editing (finishing / reopening), running and deleting
  leagues — their players, server-drawn pairings, tables (attaching a tracked game links its
  seats to the roster) and starting a table's life-counter game — **taking an assistant seat of its own at the user's online play
  tables and playing it against them**, and creating, changing and deleting price alerts — and,
  on a deployment with printers on, listing the user's thermal printers and their print jobs, and
  **printing cards, text-only slips (tabletop helpers, custom tokens) and the test page on them
  and cancelling queued jobs** (`list_printers`, `list_print_jobs`, `print_card`, `print_slip`,
  `print_test_page`, `cancel_print_job`; `PRINTER_ACCESS`, appended only when the consent
  preview's own `printers` field — `Config::printers_enabled`, never the separately fetched
  `/api/config` — is true)); for `api`, **every `AuthUser` route** (read — the
  account details including the email address, the collection / wish list / sealed
  products, decks, binders, the life counter, catalog search) and **every `WritableUser` route**
  (write — including importing into or replacing the collection, creating and deleting
  decks, restoring and deleting deck snapshots, creating, editing and deleting binders —
  placing a card in a linked binder can add it to the collection — changing the username and
  display settings, and making the collection, wish list, decks or binders public — and, with
  printers on, printing on the user's printers: cards, the test print, raw rasters and text-only
  slips (tabletop helpers, custom tokens), `PRINTER_ACCESS`). So a new route on `AuthUser`/`WritableUser` (or a new MCP tool) means
  revisiting that wording and its unit spec (`lib/__tests__/oauthConsent.spec.ts`); keep it
  a short lead plus a compact list the card shows on a phone. The `mcp` entry also states what
  the grant can **never** do (`notGranted`: the email address, changing account settings
  (the username and display currency are read, never written) and the password,
  API keys and connected apps, where alerts are sent, the user's own play seat, any other
  seat's hidden cards except those shown to the assistant's seat or that it controls, photo
  scanning) —
  a new tool that reaches any of those must change that line too. The MCP grant's prompts
  (static text) and deck resources (the read `get_deck` / `list_decks` already perform) add
  no power, so they need no wording of their own — a prompt or resource that did would.
- **Only hashes are stored.** Client ids, codes, access and refresh tokens are opaque
  256-bit values persisted as `secret::sha256_hex`; the plaintext leaves the server once
  (registration response / redirect / token response).
- **Consent is `SessionUser`.** `POST /api/oauth/authorize{,/preview}` and
  `/api/auth/oauth-grants{,/{id}}` take `SessionUser`: neither an API key nor an OAuth
  token (403) may ever approve a grant or enumerate/revoke them. Preview and approve share **one**
  validation (`oauth::authorize::validate`) — approve never trusts that a preview ran.
- **Never redirect on a bad client or redirect URI — and never without a click.** An
  unknown `client_id` or a missing/unregistered `redirect_uri` is an ordinary HTTP 400 with
  **no** redirect target. Only after both are verified are other errors reported to the
  client, and even then the preview hands them to the page as **data**
  (`{kind: "redirect", client, error, error_description, redirect_to}` — the host is the
  consent card's) and the error redirect (with `state` and `iss`) is delivered only after
  an explicit click: registration is open, so a registered redirect URI is not a trusted
  one, and a preview that navigated by itself would be an open redirector (RFC 9700
  §4.11.2). `validate` returns that error as structured data (`AuthorizationError`) for
  both callers. Its `error_description`s are fixed, **server-authored** strings that
  **never quote request input** (an unknown `scope` token, a `resource`, …): the page shows
  them on the real site beside the **Return to {host}** button, and an echo would let an
  openly registered client put its own prose there (the same string rides the redirect URL). Redirect URLs are built server-side (`oauth::redirect::build`, the `url`
  crate).
- **Redirect URIs are https-or-loopback only.** Registration accepts `https://`, or
  `http://` on `localhost` / `127.0.0.1` / `[::1]`; no fragment, no userinfo, no
  whitespace (`redirect::validate_for_registration`). Matching is exact string comparison
  except that a loopback URI ignores the port (RFC 8252 §7.3). A client's `logo_uri` /
  `client_uri` is never stored or rendered. The self-reported `client_name` goes through
  `clients::sanitize_client_name` (control **and** bidi-control characters stripped, so an
  override can't reorder the page's "not verified" label) at registration, and again on
  every read-back (`clients::display_name`).
- **Codes are single-use; a replay revokes the grant.** The PKCE verifier is checked
  before the spend; the spend is an atomic conditional update of `consumed_at`; a spent
  code presented again revokes the grant its first exchange stamped in `grant_id`. Spent
  codes are kept 24 h past expiry for exactly that. Every code failure is the same
  `invalid_grant`. The grant an exchange creates records `redirect_host` — the
  `host[:port]` of the redirect URI that code was delivered to, which is what the
  connected-apps list shows (never "the client's first registered URI": a client may
  register several hosts, and the list must agree with what the consent page displayed).
- **Refresh tokens rotate with reuse detection.** Every refresh spends the presented token
  atomically and issues a new pair in the same transaction; a spent token presented again
  within `REFRESH_REUSE_GRACE` (5 s) is a benign race (`invalid_grant`, grant kept), after
  it reuse **revokes the grant**. Rejections are decided as data and committed, so a
  revocation is never rolled back by the error answer (the `auth::refresh` pattern).
  Spent refresh tokens are kept until 30 days past expiry.
- **Revocation is the grant.** Every token resolution joins its grant and requires
  `revoked_at IS NULL`; the list's revoke, RFC 7009 `POST /api/oauth/revoke`
  (`oauth::tokens::revoke_by_token` — any token of the grant still on record, live or
  rotated out, presented with **its own** client's id), a code replay, a refresh reuse and a
  password reset all just stamp the grant. The revocation endpoint answers every
  well-formed request with the same empty `200` (unknown token, another client's, unknown
  client) — it must never become an oracle.
- **Password reset revokes every grant — including one racing it.** `oauth::grants::revoke_all_for_user`
  runs in the reset transaction beside the refresh-token and API-key sweeps, and also spends
  any code still outstanding for the user. A code records the approving session's
  `session_version` (from the `SessionUser` that approved it), and the exchange takes the
  reset's per-user lock (`auth::refresh::lock_user_session_state`) before it claims the code
  and re-checks that generation under it: an exchange that wins the lock creates a grant
  the reset's later sweep sees and revokes; one that waits finds the code spent or its
  generation moved on (`invalid_grant`) — so on Postgres's READ COMMITTED neither an
  in-flight exchange nor a code minted between the approve's session check and the reset's
  commit outlives the reset (`integration_pg::password_reset_and_code_exchange_are_serialized_on_pg`,
  `oauth::tests::a_code_minted_before_a_password_reset_cannot_be_exchanged`). Account
  deletion removes the user's tokens, codes and grants outright under the same lock (§ Auth);
  the registered client, which is nobody's, stays.
- **Rate limiting.** `/api/oauth/register` and `/api/oauth/token` have their own per-IP
  classes (`IpRoute::OAuthRegister` 30/min, `IpRoute::OAuthToken` 120/min — deliberately
  loose, see `tradeoffs.md`; `/api/oauth/revoke` shares the token endpoint's); the
  `SessionUser` routes live in the `private` group (per-user General + `no-store`).
  Every response the token and revocation **handlers** give — success or error — carries
  `Cache-Control: no-store` and `Pragma: no-cache`, and their errors are the RFC 6749
  shape, never the app's `{"error": message}` (the `OAuthForm` extractor maps a bad body
  to `invalid_request`). Two answers come from outside the handlers and keep the app's
  shape: the per-IP limiter's `429` (`{"error"}`, `Retry-After`, `no-store`, no `Pragma`)
  and an internal failure's `500` — `api-contracts.md` documents both.
- **`.well-known` routing in split deploys.** The discovery documents (the
  authorization-server metadata, `oauth-protected-resource/api`, and with `MCP_ENABLED` the
  bare and `/api/mcp` MCP forms) live at the origin root, so — exactly like `/sitemap.xml` — every split deploy must proxy
  `/.well-known/oauth-authorization-server` and `/.well-known/oauth-protected-resource*` to
  the API: `deploy/Caddyfile`, `deploy/edge.Caddyfile`, `deploy/web.Caddyfile` and the Vite
  dev proxy (`web/vite.config.ts`). `deploy/do.Caddyfile` and the combined image send
  everything to the API already. Their bodies are built from `PUBLIC_SITE_URL`
  (`Config::oauth_issuer` / `mcp_resource_url` / `api_resource_url`), so that must be the
  real public origin. The split-deploy matchers are `oauth-authorization-server*`,
  `oauth-protected-resource*` and `openid-configuration*`, so every discovery probe (the
  never-served OIDC and path-suffixed variants too) reaches the API's 404; whenever the API
  serves SPA documents (`WEB_ROOT` or `WEB_SHELL_URL`), `build_router` adds 404 catch-alls for those three families (bare + `/{*rest}`, the
  bare one only when no real route serves it) so a probe never gets the SPA's `index.html`
  with a 200 — `security_tests/web_root.rs` pins it.
- **The consent page only relays; the server decides.** `/oauth/authorize`
  (`web/src/views/OAuthAuthorizeView.vue`, engine `composables/useOAuthAuthorize.ts`)
  passes the eight query parameters through verbatim (`lib/oauthConsent.ts`
  `authorizeParamsFromQuery` — first value of a repeat, nothing normalised) and **never
  auto-approves**, not even an app approved before: every grant is an explicit **Allow**
  click, and one decision per page load (both buttons disabled from the click on, so a
  double click can't mint two codes). A **400 is an error page, never a redirect**; a 404
  means the feature is off. The page **only ever navigates to an `http(s)` `redirect_to`
  the server returned**, through the one gate `safeClientRedirect` (and the
  `lib/externalNavigation.ts` `leaveSite` seam) — it never composes a redirect URL. The
  client's name, host and error messages are **untrusted text**: interpolated, never
  `v-html`, and the name is labelled self-reported and wrapped in `<bdi>` wherever it is
  rendered inline (consent card, client-error card, the API & apps page's connected-apps list and
  revoke dialog — the shared markup is `components/oauth/OAuthClientName.vue` /
  `OAuthClientHost.vue`). **Nothing navigates without a click:** a `kind: "redirect"`
  preview is the `client-error` phase, rendered in place (the name, the server-authored
  `error_description` — still as text, the server-computed host, "nothing was shared"), and its
  `redirect_to` is followed only through the one **Return to {host}** button — the same
  gate, disabled from the click on like the decision buttons. The "Connected apps" card
  (`components/account/ConnectedAppsManager.vue`, on the API & apps page `/integrations`)
  renders nothing when the grants list 404s — it shows a loading line early only when `GET /api/config` says `oauth_enabled`, and
  otherwise stays hidden until the list answers, so an OAuth-off site never flashes it. The sign-in round-trip carries the full authorize URL as `?redirect=`;
  `safeInternalPath`'s length bound (`MAX_INTERNAL_PATH_LENGTH`, 8 KiB — the open-redirect
  rules are length-independent) is sized for it, and a longer path reaches login as
  `?redirect_dropped=1` (`loginRedirectQuery`), which the login page explains instead of
  silently landing the user on `/`. Sign-up carries the same path through the emailed
  completion link, so the server's bound (`MAX_INTERNAL_REDIRECT_LEN` in
  `handlers/auth.rs`) is the same 8 KiB — keep the two equal, or a path the SPA kept is
  silently dropped at registration.

## MCP server

The remote [Model Context Protocol](https://modelcontextprotocol.io) endpoint `/api/mcp`
(`MCP_ENABLED`, off by default; domain `api/src/mcp/`, wire shapes in
[`api-contracts.md`](./api-contracts.md#mcp-server), rationale in
[`tradeoffs.md`](./tradeoffs.md#mcp-server)).

- **Off means absent.** Registered only when `Config::mcp_enabled` (the router's flag-gated
  group, like the OAuth and mirror groups); off, `/api/mcp` is a 404. It is mounted with
  `route_service` (not a REST endpoint), so it is not in OpenAPI and needs no
  `INTENTIONALLY_UNDOCUMENTED` entry — the OpenAPI `info.description` mentions it in prose.
- **Authentication runs before JSON-RPC, and a rejection is always a real 401 challenge.**
  `mcp::auth::require_mcp_credential` sits in front of the `rmcp` service; a missing,
  malformed, unknown, expired, revoked or wrong-audience credential is `401` with
  `WWW-Authenticate: Bearer resource_metadata="{PUBLIC_SITE_URL}/.well-known/oauth-protected-resource/api/mcp", scope="read write"`
  (plus `error="invalid_token"` when a bearer was presented) — hosted clients only start
  OAuth on exactly that. Never answer an auth failure as a JSON-RPC error or a 200.
- **Delegated credentials only.** Accepted: an OAuth access token whose grant is for the MCP
  resource (`oauth::resolve_access_token` / `PreresolvedOAuthToken::authenticate` with
  `OAuthAudience::Mcp`) and a `tcgl_` API key. A session JWT and an API-audience `tcgo_`
  token are `401`. The middleware consumes the per-user limiter's stash (`PreresolvedApiKey` /
  `PreresolvedOAuthToken`, or the `UnresolvedDelegated` miss marker) through the shared
  `auth::bearer::authenticate_delegated` seam instead of a second lookup, and inserts an
  `McpPrincipal { user, can_write, via }` that tools read from the request parts.
- **Write scope lives in one seam.** `/api/mcp` is a single POST route, so scope cannot be
  the extractor. `mcp/server.rs`'s dispatch refuses every write tool (`is_write_tool`) for a
  read-only credential (a `read` key or `read` grant) **before** its arguments are read,
  answering `isError: true` with a message that names the fix — nothing is written. Of the
  one hundred and eleven tools (one hundred and five when printers are off — `tool_list_for` drops
  the six printer tools, `tools::printers::NAMES`), fifty read and sixty-one write: `add_cards`, `remove_cards`,
  `change_card_printings`, `add_products`, `remove_products`, `import_collection`, `import_deck`, `create_deck`,
  `update_deck`, `delete_deck`, `copy_deck`, `add_deck_cards`, `remove_deck_cards`,
  `move_deck_cards`, `change_deck_card_printings`, `create_deck_section`,
  `update_deck_section`, `delete_deck_section`, `reorder_deck_sections`, `snapshot_deck`,
  `restore_deck_snapshot`, `delete_deck_snapshot`, `create_deck_folder`, `rename_deck_folder`, `delete_deck_folder`, `move_deck_to_folder`, `add_deck_to_collection`,
  `fill_binder_gaps`, `add_binder_gaps_to_wish_list`, `set_sharing`, `start_life_game`, `change_life`, `undo_life_change`, `finish_life_game`,
  `update_life_game`, `delete_life_game`, `add_life_player`, `update_life_player`,
  `remove_life_player`, `reorder_life_players`, `create_league`, `update_league`,
  `delete_league`, `add_league_player`, `update_league_player`, `remove_league_player`,
  `pair_league_round`, `add_league_match`, `delete_league_match`, `start_league_match`,
  `join_play_room`, `load_play_deck`,
  `play_action`, `leave_play_room`, `create_price_alert`, `update_price_alert`,
  `delete_price_alert`, `print_card`, `print_slip`, `print_test_page` and `cancel_print_job`; a new write tool must be added to `is_write_tool` (a test pins every
  tool's `readOnlyHint` to that predicate, the write list and its count — a deliberate
  tripwire at 61 — and which thirty-one writes are destructive, i.e. delete, overwrite or clear
  something stored: `remove_cards`, `change_card_printings` (it removes copies of one printing
  and can delete its row), `remove_products`, `import_collection` (replace mode
  deletes every card the import lacks), `update_deck`, `delete_deck`, `remove_deck_cards`,
  `change_deck_card_printings`, `update_deck_section`, `delete_deck_section`,
  `restore_deck_snapshot` (it replaces the deck's sections and cards), `delete_deck_snapshot`,
  `rename_deck_folder`, `delete_deck_folder`, `set_sharing` (it overwrites a stored flag, and
  a publish cannot be taken back from whoever saw it), `undo_life_change` (it removes a
  recorded change), `update_life_game`, `delete_life_game`, `update_life_player`,
  `remove_life_player`, `update_league` (it overwrites stored settings), `delete_league`,
  `update_league_player`, `remove_league_player`, `delete_league_match`, `load_play_deck` (it
  replaces the seat's loaded deck), `play_action`
  (a move — a concession above all — cannot be taken back), `leave_play_room`,
  `update_price_alert`, `delete_price_alert` and `cancel_print_job` (the queued print is dropped); `security_tests::mcp`
  pins the same lists over the wire). Right after that check — so a read-only credential still
  gets its own refusal — the same seam refuses a **write** tool's call whose arguments carry a
  key its advertised input schema does not declare, or a `preview` that is present but not a
  boolean (`null` included), with `isError: true`, the key named and nothing written
  (`server.rs` `refuse_undeclared_arguments`, the allowed keys read once off `tool_list()`'s
  schemas into `WRITE_TOOL_ARGUMENTS` — never a hand-kept list); the deck seal's argument check
  runs after it. Serde alone ignores an unknown
  key and reads `null` as absent, so `preview: true` on one of the forty-five write tools that
  have no preview (the four play-table writes among them), a misspelled `previw`, or
  `preview: null` would otherwise run as the **real**
  write the assistant meant to dry-run before asking for confirmation; `preview` on a tool
  without one answers that the tool has no preview and nothing was changed. The guard needs the
  schema's property names to be exactly the keys serde accepts: a write tool's input struct
  takes no `#[serde(alias)]` (serde would accept a key the schema does not show, and the seam
  would refuse it). The check is **top-level only**: a stray key inside an item of a list
  argument (`items: [{…, preview: true}]`) is still dropped by serde, as it always was. A
  `play_action` move (`action`, or any item of `actions`) is the exception, closed by serde
  itself: `PlayAction` is `deny_unknown_fields` (its field-less moves are empty struct
  variants — serde ignores extra keys on an internally tagged *unit* variant), because an
  optional field's absence there is a *different* move (no `cards` = the whole hand shown, no
  `face_down` = exiled face up), so a misspelled key is the JSON-RPC `-32602` naming it, read
  before any move of the call is made; `null` still means absent (`action.rs`
  `a_move_with_a_key_it_does_not_take_is_refused_not_made_another_way`,
  `security_tests::mcp_play` `a_move_with_a_key_it_does_not_take_is_refused_and_nothing_moves`).
  Read tools are not guarded — an ignored argument on a read changes nothing.
  Pinned by `server.rs` `a_write_tool_refuses_an_argument_its_schema_does_not_declare` and
  `security_tests::mcp_preview_refusals` (every preview-less write tool, the database — and the
  play table — unchanged; `previw` and `null` on a previewable one; `false`/absent still the
  real write; the read-only refusal first). Every read that spends a stricter budget
  (`get_deck_analysis`, `get_holdings_analysis`, `get_buy_list` — its `binder` source too —
  `get_shared_cards`,
  `get_buildable_precons`, `get_needed_cards` with a `precon`, `export_holdings`) is still a
  **read** tool.
- **The user confirms every change — with two owner-approved carve-outs.** The server
  `instructions` state the rule **generically** — before any tool that changes something, show
  the user exactly what will change ("the tool's description says what to show") and get their
  explicit confirmation; preview first where a tool takes `preview: true` — and **every** write
  tool's description but six requires explicit confirmation before each write call, each one
  **ending with** its kind's sentence, which is the one home of what to show.
  The sixteen previewable tools' sentences (below) tell the assistant to call with
  `preview: true` **first**, show the user what the preview returned, then make the real call
  only after explicit confirmation: `add_cards` / `remove_cards` / `change_card_printings` show
  the exact cards (name, set, collector number, quantity, foil, image link) and the preview's
  resulting counts — `tools::CARD_CONFIRMATION`; the printing change shows both printings;
  the four deck **card** tools (`add_deck_cards`, `remove_deck_cards`, `move_deck_cards`,
  `change_deck_card_printings`) the exact change (name, set, collector number, quantity, foil
  or not, section, and which deck; no image link required) with the preview's counts and
  sections — `tools::deck_cards::DECK_CARDS_CONFIRMATION`; `create_deck` / `update_deck` /
  `delete_deck` keep the preview-less `tools::DECK_CONFIRMATION` (the same fields), and
  `delete_deck` also shows the deck's name and card count and says it cannot be undone; the
  folder tools `FOLDER_CONFIRMATION` (which folder or deck, its new name or place),
  `create_deck_section` / `update_deck_section` / `reorder_deck_sections`
  `SECTION_CONFIRMATION` ("which deck and section", its new name, place or flag),
  `delete_deck_section` `tools::deck_section_write::SECTION_DELETE_CONFIRMATION` (preview
  first; "which deck and section" and where its cards go — the preview's `deleted.moved_to` and
  `deleted.card_count`), `add_products` / `remove_products` `PRODUCT_CONFIRMATION` (preview
  first; name, set, quantity, foil or not, "which list", and the preview's counts),
  `add_deck_to_collection` `COLLECTION_ADD_CONFIRMATION` (preview first; which deck or precon,
  how many cards and copies, and that a second call adds them again); `fill_binder_gaps`
  `tools::binders::FILL_CONFIRMATION` (preview first; which binder and which cards go into which
  pockets — the preview's `placed`), `add_binder_gaps_to_wish_list`
  `tools::binders::WISHLIST_CONFIRMATION` (preview first; which binder and the preview's counts);
  `import_collection`
  `tools::transfer::COLLECTION_IMPORT_CONFIRMATION` (for pasted content preview first and show
  its counts; a link cannot be previewed, so show the link — either way the source, the pasted
  list's line count, the mode and what it does, and for replace that every card not in the
  import "will be removed from the collection", the preview's `removed_cards`), `import_deck`
  `tools::transfer::DECK_IMPORT_CONFIRMATION` (for pasted content preview first and show the
  deck it returned — name, card count, the cards left out; for a link the link and that the
  deck keeps the provider's name — and that calling it again "creates a second deck");
  `copy_deck` `tools::deck_copy::COPY_CONFIRMATION`
  (which deck, whose when it is another user's public deck, and what the copy will be called);
  `set_sharing` `tools::sharing::SHARING_CONFIRMATION` (which list or deck becomes "visible to
  anyone on the internet" or stops being visible, and "at which public URL");
  `start_life_game` shows the seats, decks/commanders, format and starting life
  (`tools::life::START_CONFIRMATION`), `finish_life_game` the winner or draw and that a
  finished game's result, life totals, players and history can no longer be changed — its name,
  format and tracked counters still can, and it can still be deleted
  (`tools::life::FINISH_CONFIRMATION`), `update_life_game` which
  game and each setting's new value (`GAME_EDIT_CONFIRMATION`), `delete_life_game` which game,
  that it cannot be undone and that a finished game's result leaves its decks' records
  (`GAME_DELETE_CONFIRMATION`), `add_life_player` / `update_life_player` /
  `reorder_life_players` which game, which player and what changes (`PLAYER_CONFIRMATION`),
  `remove_life_player` which player, that their recorded changes go with them and that it
  cannot be undone (`PLAYER_REMOVE_CONFIRMATION`); the league writes `tools::leagues`'
  `LEAGUE_CONFIRMATION` (`create_league` / `update_league`: which league and each setting's new
  value), `LEAGUE_DELETE_CONFIRMATION` (which league, that its players, rounds and standings go
  with it and it cannot be undone), `LEAGUE_PLAYER_CONFIRMATION` (the three roster tools: which
  league and player, and what changes) and `LEAGUE_MATCH_CONFIRMATION` (`pair_league_round`,
  `add_league_match`, `delete_league_match`, `start_league_match`: which league and what — the
  round's method and pod size, a table's players or game and round, which table) — none
  previewable, none a carve-out; `snapshot_deck` / `delete_deck_snapshot`
  which deck and which snapshot and what the call does
  (`tools::deck_snapshots::SNAPSHOT_CONFIRMATION`) — a snapshot taken as the first step of a
  deck edit is shown as part of that edit's plan and confirmed **with** it (one confirmation
  for the plan, never none: this is not a carve-out, and the test keeps the exempt set at two);
  `restore_deck_snapshot` `tools::deck_snapshots::RESTORE_CONFIRMATION` (preview first; which
  deck and which snapshot, and "what the deck will gain and lose" — `compare_decks` for the
  cards, the preview's `restored_cards` and `skipped`); the price-alert writes
  `tools::alerts::ALERT_CONFIRMATION` (the card or sealed product, finish, direction and USD
  threshold, and for a change or deletion which existing alert — its `alert_id` and current
  settings). The first carve-out is exactly **`change_life` and
  `undo_life_change`**: no second confirmation, because the user's own statement of the change
  ("I'm at 34", "undo that") is the instruction — but their descriptions (ending with
  `tools::life::STATED_CHANGE`) and the instructions say to call them only for a change the
  user explicitly stated, never one the assistant inferred or guessed, to ask when the
  player/counter/amount is ambiguous, and to report the resulting totals. The second is exactly
  the play table's four writes — **`join_play_room`, `load_play_deck`, `play_action` and
  `leave_play_room`** (`tools::play::PLAY_CARVE_OUT`, which each of their descriptions ends with
  and the instructions restate): join a room, load a deck or leave only when the user has
  explicitly asked the assistant to play in that room, naming its code (that request is the
  instruction; the deck is the one they chose, or the assistant asks); once seated, moves at the
  assistant's **own** seat in that room are the game the user asked for and need no per-move
  confirmation — and it covers only that seat in that room, never another seat, another room or
  any other tool. Unit tests read the
  write set off `is_write_tool`: every tool name the instructions mention must be a real tool
  (a rename cannot dangle), the write tools their "The only exceptions:" sentence names must be
  exactly the six carved out, the instructions must hold the generic rule, the preview rule and
  both carve-outs' scope sentences in that order before anything else, within
  `INSTRUCTIONS_MAX_CHARS` (3,000 — clients truncate instructions; `tradeoffs.md`), exactly
  fifty-five write tools' descriptions must ask for explicit confirmation, and every write tool's
  description must end with the sentence its row
  of the test's tool → sentence table (`closing_sentence_of`) gives (a new write tool with no
  row fails it); every sentence but `STATED_CHANGE` and `PLAY_CARVE_OUT` contains "explicit
  confirmation", and the tools whose description lacks it must be exactly the six in
  `STATED_CHANGE_TOOLS` and `PLAY_TOOLS` (`the_play_carve_out_is_the_users_request_and_covers_only_the_assistants_seat`
  pins the play sentence's scope and `get_play_table`'s how-to and deck-seal text). It also
  pins what each sentence shows ("image link", "section, and which deck" — `DECK_CONFIRMATION`
  and `DECK_CARDS_CONFIRMATION` both — "which deck and section" — `SECTION_CONFIRMATION` and
  `SECTION_DELETE_CONFIRMATION` both — "what the deck will gain and lose", "which list", "its
  new name or place", "calling it again adds them again",
  "visible to anyone on the internet", "at which public URL", "will be removed from the
  collection", "creates a second deck", the alert's fields, the copy's name and whose deck,
  the import's source and mode) and that every deletion that cannot be taken back says "cannot
  be undone" in its description — the per-kind lists that used to be repeated in the
  instructions live only in these sentences now. Never soften
  any of that wording — the replace-import and publishing warnings least of all — and never
  widen either carve-out to another tool: the life-counter management writes are structural
  edits, not a stated life change, and confirm first; and the play carve-out is a game the user
  started, never licence to act anywhere else.
- **The instructions are short; the tool list has a byte budget.** `server.rs` `INSTRUCTIONS`
  is capped at `INSTRUCTIONS_MAX_CHARS` (3,000 characters, test-pinned: clients truncate server
  instructions — Claude Code at 4,096) and ordered by importance: what TCGLense is, the generic
  confirmation + preview rule and both carve-outs, a few conventions (deltas, addressing — the
  commander sits in the section named Commander — USD, `handle`, `get_catalog_info`), where to
  start per area, and the deck-resource / prompts pointer. Everything else lives in the
  description of the one tool where the assistant needs it — a clause about a tool goes in that tool's description, never back into the instructions.
  Every input schema passes through `tools::input_schema`, whose `strip_schema_noise` drops the
  root `$schema` (since the 2025-11-25 spec a schema without one is JSON Schema 2020-12, the
  dialect rmcp generates), the type-name `title` at the root and on `$defs` entries,
  `"default": null`, and integer `format`s (`uint32`, `int64`, …) — never a property name,
  `required`, `type`, `enum`/`const`, bound or description, so `refuse_undeclared_arguments`,
  the deck seal's schema walk, the previewable-tool detection and `play_action`'s `Action`
  mirror read what they always did (`tools::tests::every_served_input_schema_is_stripped`).
  The serialized tool list stays under `TOOL_LIST_BUDGET_BYTES`
  (`the_tool_list_stays_under_its_byte_budget`); `print_tool_sizes` (`#[ignore]`d: `cargo test
  --bin tcglense-api print_tool_sizes -- --ignored --nocapture`) shows where the bytes are. A new
  tool or a longer description that trips the budget trims first and raises it deliberately
  (250,300 bytes before the diet, 157,908 after, 160,279 with `play_action`'s closed moves — rounded up to 157 KiB — and 172,267 with the twelve league tools, so the budget was raised deliberately to 169 KiB, then to 170 KiB for the two printer tools and to 175 KiB for the five binder tools — 179,028 bytes with them — and to 179 KiB for the four further printer tools — 182,442 with them).
- **A tool definition is prompt text: model-facing words only, each fact once.** The `///` doc
  comments on an MCP input type — its fields, the type and its enum variants — become the
  schema's descriptions, served to the model on every connection: implementer notes (a REST
  twin, a core's name, history) go in `//` comments, never `///`. Each fact is stated once —
  workflow, caveats and when-to-use in the tool description, a parameter's own fact on that
  parameter, an enum in one place (the parameter or its variants) — not in both; the schema's
  own type, enum values, bounds and required-ness get no prose (a default the code applies
  does); the result is not narrated field by field, only what the assistant needs to choose
  the tool or to read a non-obvious field honestly. A parameter shared across tools keeps one
  core wording (a tool adds only its qualifier, e.g. the imports' "(pasted content only)"):
  `game`: `Default "mtg", the only game.`; `preview`: "Dry run: writes nothing, answers what
  the real call would, marked `preview: true`.", its phrases pinned by
  `every_previewable_tool_says_so_and_previews_first`. The *why*: `tradeoffs.md`.
- **A preview is the real call, rolled back — never a second copy of a core** (issue #774).
  Sixteen write tools take an optional `preview` — `add_cards`, `remove_cards`,
  `change_card_printings`, `add_products`, `remove_products`, `add_deck_to_collection`,
  `import_collection`, `import_deck`, `add_deck_cards`, `remove_deck_cards`, `move_deck_cards`,
  `change_deck_card_printings`, `delete_deck_section`, `restore_deck_snapshot`,
  `fill_binder_gaps`, `add_binder_gaps_to_wish_list` — and with
  `preview: true` answer the real call's shape plus `preview: true` (the key is absent on a
  real call, `preview::is_false`) with nothing written. One seam, `mcp/tools/preview.rs`: once
  the arguments are checked and the deck loaded, the tool opens **one** transaction
  (`preview::begin` / `begin_if`), hands it to the cores' any-connection forms
  (`adjust_card_holding_in`, `move_card_holding_in`, `adjust_product_holding_in`,
  `adjust_deck_cards`, `move_deck_card_between_on`, `change_deck_card_printing_on`,
  `create_section_on` — a section an add/move would create is created inside it —
  `delete_section_on`, `restore_deck_snapshot_on`, `finish_deck_import`,
  `binders::fill_reservations_on` — its `begin_binder_write` a savepoint under the preview's
  transaction — `gaps::wishlist::add_gaps_to_wishlist_in`, and `deck_detail_on` /
  `deck_ref_on` / `binder_detail` for the answer), builds its answer from what they returned and `discard`s the
  transaction. A core that opens its own transaction opens a **savepoint** under it, so each
  item keeps a real call's atomicity — a refused item rolls back alone, a later item sees an
  earlier one's write (two removals of one card compose, A→B then B→C chains) — and the
  preview's per-item outcomes are the real call's. The side effects outside a real write's
  transaction are skipped (`bump_surface_holdings`, `after_product_write`, `bump_holdings`),
  and so is the assistant snapshot (below). **The collection imports are plan-only:**
  `import_collection` (pasted content, `collection::file_import_preview_for`) and
  `add_deck_to_collection` (`add_deck_cards_to_collection_with` /
  `add_precon_cards_to_collection_with`) pass `collection_import::Apply::Preview` to
  `reconcile::reconcile_in`, which never calls `apply_plan` (§ Collection import).
  `import_deck` resolves on the pool (`decks::plan_deck_import`, reads only) and inserts in the
  rolled-back transaction (`finish_deck_import`). **A link (`url`) source refuses `preview`** on
  both imports, with the shape checks — before the rate charge, a job or a provider fetch.
  `create_deck` is not previewable (its cores commit the deck before the cards). The couplings:
  while the transaction is open **every** read and write goes through it, never `state.db` (a
  pool read misses the transaction's own writes, and on the one-connection SQLite pool waits
  forever for the connection it holds); an id a preview drew never reaches the answer
  (`restore_deck_snapshot` omits `undo_snapshot`, `import_deck` answers `deck_id` / `url`
  `null`); a preview is still a write call — refused for a read-only credential by the
  dispatch before its arguments are read, and charging the real call's rate class (Import for
  the three import-class tools and the two binder gap writes). `preview` on any other write tool, a misspelled flag, or a
  non-boolean `preview` is refused by the dispatch with nothing written — never run as the
  real call (`refuse_undeclared_arguments`, above); the instructions say so right after the
  preview rule. A new previewable tool keeps all of that, takes
  `preview: Option<bool>`, says `preview: true` in its description and ends with a
  preview-first confirmation sentence, and gets a case in `security_tests::mcp_preview_holdings`
  / `mcp_preview_decks` (the preview answers what the real call then answers from the same
  state; every table and `updated_at` untouched; no analytics version bumped; no snapshot left
  or pruned; read-only refused; the same rate class). The previewable tools are read off the
  input schemas (a `preview` property) and pinned at sixteen; each of their descriptions must
  say `preview: true` and end with a closing sentence that asks for the preview first, and no
  other write tool's closing sentence mentions a preview (`server.rs`
  `every_previewable_tool_says_so_and_previews_first`). The instructions state the preview rule
  generically ("where a tool takes `preview: true`, call it with that first …"), never as a
  list of names.
- **An assistant's deck edit is preceded by an automatic snapshot — one per 30-minute window,
  through one seam** (issue #774). `mcp/tools/deck_snapshots/autosnapshot.rs`
  `before_deck_edit` → `snapshots::take_assistant_snapshot` is called by **exactly** the eight
  tools that change an existing deck's sections or cards — `add_deck_cards`,
  `remove_deck_cards`, `move_deck_cards`, `change_deck_card_printings`, `create_deck_section`,
  `update_deck_section`, `delete_deck_section`, `reorder_deck_sections` — once, after
  `load_deck` and every argument check, on the real branch only, in its own transaction
  committed **before** the edit's. So every whole-call refusal the tool can decide from its
  arguments and the deck's already-read sections comes **before** it. Three are the tool's
  own checks, in the tool's own words (they already ran first): a name clash
  (`DeckSections::check_new_name`), an update that changes nothing, and a reorder not naming
  each section once. Two reuse the core's own error, so the wording cannot drift: deleting the
  deck's only section (`DeckSections::check_deletable` → `decks::last_section_error`, the
  core's 409 — a preview answers the same), and the per-deck section cap — `create_deck_section`, and an
  add/move whose missing target sections would pass it (`DeckSections::check_room` →
  `decks::section_cap_error`, the core's 422; `deck_cards::resolve_on` / `deck_move::dry_run_on`
  resolve every item, writing nothing, before the snapshot, and `create_missing` creates no
  section of a refused call). A refusal the tool cannot decide from what it has read — the
  core's per-card quantity cap, read inside the adjust transaction — can still follow a
  snapshot; per-item failures inside a batch never refuse the call. It takes an `assistant` snapshot (§ Decks) unless the deck's
  newest one is younger than `ASSISTANT_SNAPSHOT_QUIET` (30 minutes from that snapshot, not
  from the last edit), and the tool returns it as
  `auto_snapshot` (absent when none was taken). Never by a preview, by
  `restore_deck_snapshot` (it takes its own undo), the snapshot tools, `update_deck` (a restore
  never brings the header back), `delete_deck`, the tools that make a new deck (`create_deck`,
  `copy_deck`, `import_deck`) or the folder tools — and never by REST or the web app. Each of
  the eight descriptions carries `autosnapshot::AUTO_SNAPSHOT_RULE` before its closing
  confirmation sentence (pinned by `server.rs`' tests, as is the "no automatic snapshot is
  taken" in the preview-first sentences of the five previewable ones —
  `DECK_CARDS_CONFIRMATION`, `SECTION_DELETE_CONFIRMATION`); `security_tests::mcp_deck_autosnapshot` pins one per window per tool, the
  budgets, the undo, and none for a preview, the other deck tools, REST or a refused call
  (a read-only credential, a foreign deck, a bad argument, and each section-decided refusal
  above — after which the next real edit still takes its snapshot).
- **Tools call the in-process cores, never HTTP and never a copy.** `search_cards` without a
  `filter` = the universal search's card leg (`handlers::catalog::search_cards`), with each hit the query
  matched by name alone (every word in the card's name) swapped for the newest non-★
  printing of that name through the importers' own `resolve_newest_printing_by_name` (one
  batched resolve per call; no filter of its own beyond the importers' — see
  `tradeoffs.md`) — a hit a set/number word picked keeps that printing, and a query word
  that is **exactly a set code** pins that set even when it is also part of the name (the
  name's printing there, by collector number if one is named, else the newest; one batched
  fetch) — so "the first result is the newest printing unless you named a set"; `search_cards`
  **with** a `filter` = the all-cards listing's own builder (`handlers::catalog::filter_cards`
  over `card_search_query`, the builder behind `all_cards_query`, so a filter or sort added
  to the listing is here too), the filter compiled once up front by the listing's compiler
  (`CardFilter::parse`; malformed = the whole call refused), each query an every-word name
  condition (`every_word_matches_with` + `indexed_name_like` — never a set code or number),
  defaults `unique:cards` + EDHREC order that the filter's own `unique:` / `order:` /
  `direction:` override as on the listing, **no** newest-printing swap (it would replace the
  printing the filter matched), one row of over-fetch for `has_more` (never a `COUNT(*)`), and
  a static `note` on an empty first page (an unknown art tag, oracle tag or set code matches nothing);
  filter mode with at most one query pages through `filter_cards`' `offset` (the same builder from
  row `(page − 1) × limit`, every order ending on the row id) — a batch of several queries, or
  no filter, is a lookup and never pages — and since the default folds a card's printings,
  every place that teaches listing a set or looking up set + number (the `search_cards` /
  `get_set` / `list_sets` / `list_releases` descriptions and `get_set`'s `note`) says
  `set:<code> unique:prints` (`order:number` for collector order); `compact: true` on
  `search_cards` / `list_printings` / `list_holdings` drops the per-card links (and
  `set_name`) for one `links` template object built by `Links::card_templates` — the real
  links' own functions — and leaves the default wire shape untouched;
  `list_printings` = the `/prints` order without its 200-row cap, paged
  (`handlers::catalog::other_printings_page` over `all_prints_query`, the query
  `prints_query` caps — the REST `/prints` answer is unchanged),
  `search_art_tags` / `search_oracle_tags` = the `GET /art-tags?q=` / `GET /oracle-tags?q=`
  lookup cores (`handlers::catalog::search_art_tags` / `search_oracle_tags`, both over the
  kind-generic `catalog/tags.rs`), through one tool engine (`tools::tag_lookup`,
  `TagVocabulary`) — never a second matcher,
  `search_keywords` = the glossary's own name search (`catalog::keywords::search`, the
  universal search's keyword leg — no second matcher; each entry's `rule` / `rule_url` is
  `KeywordEntry::rule`), `search_rules` = the rulebook's own cores (`catalog::rules`:
  `Rulebook::lookup` for a query shaped like a rule number — via `lookup::normalize_number`,
  after `tools::rules::as_rule_number`'s thin pre-trim of a `rule` / `CR` / `§` prefix (with a
  space, a colon or nothing) and the brackets, quotes and trailing `, ; : ) .` a pasted number
  carries, so `(702.19b)`, `702.19b,` and `CR702.19b` take the number path too while a word
  query holding digits (`draw 2 cards`) stays words — and `Rulebook::search` for words; no
  second parser or matcher; the lookup's own 32 KB children bound kept). A number-shaped query the rulebook
  lacks is a per-query `error`, **never** a fallback word search (its hits would be rules
  that merely mention the digits, read as the rule asked for). Every answer carries the
  rulebook's `effective_date` and `source`, which the description (and `INSTRUCTIONS`, briefly) tell the
  assistant to cite with the rule numbers; the description also says the CR is not
  tournament policy (no MTR/IPG) and the tool does not adjudicate. Its per-call text bound
  (`RESULT_BUDGET_BYTES`, 48 KiB of serialized results spent in query order; the whole answer
  ≤ `MAX_OUTPUT_BYTES`, 52 KiB, test-pinned on the worst cases) cuts whole children or hits
  from a result's end — never a rule's text — and names every cut (`truncated`, `omitted`; a
  result with no room is its query alone; every later query's stub is reserved inside the
  budget before a result is fitted, so `results` never passes it), `list_releases` = the release
  calendar's core (`handlers::catalog::release_calendar`, which `GET /releases` wraps — the
  window's defaults, 366-day cap and messages are decided there, never in the tool; the tool
  only projects the response to a compact shape),
  `get_holdings` = the twins'
  batch-count cores (`owned_counts_map` / `wanted_counts_map`; with a `handle`, the same cores
  for the owner `public_list_owner` resolves — one list per call, the public `…/owned`
  overlays' work), `add_cards`/`remove_cards` =
  `handlers::shared::adjust_card_holding` — signed **deltas**, saturating at zero, never an
  absolute set (no tool may "set" a count); `change_card_printings` =
  `handlers::shared::move_card_holding` (one item per call of the core — see § Collection and
  wish list; it moves copies, never sets a count) — on a preview their side-effect-free
  `adjust_card_holding_in` / `move_card_holding_in` on the preview's transaction (above). The catalog reads: `search_precons` /
  `get_precon` = the precon browse's `precon_page` (still the one `filtered_query`) and
  `precon_detail`; `search_products` / `get_product` = `product_page`, `load_product`,
  `product_components`, `product_card_section_list`, `product_cards_page` (the
  `/products/{id}/…` handlers' bodies, taking the REST params as-is: `search_products`' `sort`
  / `dir` / `page`, `get_product`'s `query` → `q` — passed to the section list too, so the
  counts and the page agree — and `sort` / `dir`) plus `precons_shipped_in` (the precons whose
  `product_id` is that product, dressed like browse tiles). The deck tools:
  `list_decks` = `user_decks` (the deck list's body; its optional name filter, `None` on
  REST, is the shared `every_word_matches` rule in the query), `get_deck` = `load_deck` +
  `deck_detail` + `load_analysis` / `analyse_legality` (the `/legality` read's core),
  `create_deck` = `create_deck_for` (or, with `from_precon`, `copy_precon_into_decks`),
  `update_deck` = `update_deck_meta`, `delete_deck` = `delete_deck_row`, a missing section =
  `create_section_on` (`create_section_in`'s body on any connection), `add_deck_cards` /
  `remove_deck_cards` = `adjust_deck_cards`, `move_deck_cards` = `move_deck_card_between_on`
  — a deck core's `_on` form is its body on any connection, the `_in` / pool form a one-line
  wrapper, so a preview runs the same body on its transaction. The folder tools: `list_deck_folders` /
  `create_deck_folder` / `rename_deck_folder` / `delete_deck_folder` = `list_folders_for` /
  `create_folder_for` / `rename_folder_for` / `delete_folder_for`, `move_deck_to_folder` =
  `set_deck_folder` (after `load_deck`), `create_deck`'s `folder_id` = `create_deck_for`'s own
  folder argument. The section tools: `create_deck_section` / `update_deck_section` /
  `delete_deck_section` / `reorder_deck_sections` = `create_section_in` / `update_section_in`
  / `delete_section_on` / `reorder_sections_in`; `change_deck_card_printings` =
  `change_deck_card_printing_on`. `get_deck_analysis` = the analysis reads' `owned_deck_stats`
  / `_odds` / `_mana` / `_roles` / `_bracket` / `_tokens` / `_combos` / `_pricing` / `_goldfish` and
  `owned_deck_suggestions_body` (each runs `load_deck` itself). `add_deck_to_collection` =
  `decks::add_deck_cards_to_collection_with` (after `load_deck`) or
  `precons::add_precon_cards_to_collection_with` — the REST cores with a
  `collection_import::Apply` (`Write`, or `Preview` for `preview: true`), both
  `add_rows_to_collection`, i.e. `collection_import::merge_holdings`. The sealed-product holdings: `get_product_holdings` =
  `collection::owned_product_counts` / `wishlist::wanted_product_counts`,
  `list_product_holdings` = `owned_products_page` / `wanted_products_page` +
  `owned_product_summary` / `wanted_product_summary` (its `query` rides
  `ProductHoldingListParams.name`, a `#[serde(skip)]` field REST can never set, applied
  through `every_word_matches` in the one `product_filter` both repositories' `page` take),
  `add_products` / `remove_products` = `handlers::shared::adjust_product_holding` (a preview:
  `adjust_product_holding_in`, without `after_product_write`). Each of
  those but three is the REST handler's own body split out as a `pub(crate)` core (a pure
  move: same statuses, OpenAPI and ts-rs types), so a rule added to the REST route is in the
  tool too; the three new cores are `adjust_deck_cards` (the delta twin of the absolute
  deck-card `PUT`, no REST route yet), `adjust_product_holding` (the delta twin of the
  sealed-product `PUT`, no REST route yet — § Collection and wish list) and
  `precons_shipped_in` (a filter on `precon_decks.game` + `product_id` with no dedicated
  index — the table is a few thousand rows). Validation happens before anything is
  written: an out-of-range call is refused whole; an unknown card id is a per-item error and
  the other items still apply. The life tools ride the life counter's own cores
  (`handlers::tools::life`): `list_life_games` = `list_sessions_for`, `get_life_game` =
  `get_session_for`, `get_deck_records` = `deck_records_for`, `start_life_game` =
  `create_session_for` (a seat's deck is a `deck_id` from `list_decks` — there is no second
  way to name one — and the core's ownership check makes a foreign deck not-found),
  `change_life` = `adjust_life_for` once **per item** (each its own undoable event; shapes and
  ranges validated up front so a malformed call writes nothing, the game's ownership and
  active status checked once, then a per-item failure such as an unknown player or untracked
  counter reported on its item while the others apply), `undo_life_change` =
  `undo_life_event_for`, `finish_life_game` = `finish_session_for`. So a foreign or unknown
  game id is the cores' not-found and a finished game the cores' conflict (`isError: true`);
  layout/rotation are never arguments — a new game, or a rematch given a new seat list, gets
  the default layout for its player count (`start.rs` sends it explicitly for such a rematch;
  the REST core is unchanged), and a rematch that copies the seats keeps the earlier game's
  layout and rotations. The life management writes: `update_life_game` = `update_session_for`
  (then `get_session_for`), `delete_life_game` = `get_session_for` (the answer) then
  `delete_session_for`, `add_life_player` / `update_life_player` / `remove_life_player` /
  `reorder_life_players` = `add_player_for` / `update_player_for` / `remove_player_for` /
  `reorder_players_for` — `update_life_player` is a **patch** over that full-replace core, so it
  reads the seat first and always resends its stored rotation (REST's absent rotation means
  upright; an MCP edit must never re-seat a player), and no management tool writes `life`.
  The life answers (`tools::life::view`) carry the detail's `league` link (absent for a game in
  no league table). The league tools ride the leagues' own cores (`handlers::tools::leagues`):
  `list_leagues` = `list_leagues_for` (paged in the tool, 25 a page — at most 200 exist),
  `get_league` = `get_league_for`, `create_league` / `update_league` / `delete_league` =
  `create_league_for` / `update_league_for` (finishing and reopening are its `status`) /
  `get_league_for` (the answer) then `delete_league_for`, `add_league_player` /
  `update_league_player` / `remove_league_player` = `add_league_player_for` /
  `update_league_player_for` (a patch: `clear_link` sends both links `null`, at most one of
  `deck_id` / `commander_card_id` / `clear_link`) / `remove_league_player_for`,
  `pair_league_round` = `create_round_for`, `add_league_match` = `create_match_for`
  (`player_ids`) **or** `attach_match_for` (`game_id`, a tracked game) — exactly one per call,
  `delete_league_match` = `delete_match_for`, `start_league_match` = `start_match_for`,
  answering the new game in `get_life_game`'s shape (with its `league` link) so the life tools
  take over. So every league invariant holds there unchanged (§ Tools: leagues): the league row
  locked first, a foreign or unknown league / member / match the cores' one not-found, a
  finished league the 409. All General class (as on REST); none takes `preview` (the cores open
  their own transaction on the pool through `begin_league_write`, so a rolled-back run would be
  a second copy of them). Every league answer (`tools::leagues::view`) is bounded: the roster
  and standings whole (≤ 64), the latest three rounds or the one `round` asked for, at most
  100 tables (newest round first, a cut round's newest tables kept — a table just added to
  the latest round is always shown; `rounds_omitted` / `matches_omitted` count the rest, `round` + `table_page`
  page back through a round's older tables) and 100
  per-deck records (`deck_records_total` exact). A default deck is a `deck_id` from
  `list_decks` — the key the deck seal reads, so a sealed deck is refused like any other;
  `get_league` names a deck by id and name with its league record, as `get_life_game` /
  `get_deck_records` do, never its cards.
  The newer families, each over the REST body split out as a `pub(crate)` core (the same pure
  move): `get_card` = `catalog::card_detail` plus `card_ruling_list`, `card_price_history`,
  `card_combo_list` (with `shared::combos::combo_data_available`, the probe `analyse_combos`
  now calls too), `card_sealed_refs`, `precons::card_precon_page`, `card_art_tag_list`, `card_oracle_tag_list`;
  `list_sets` / `get_set` = `all_sets` / `set_detail`, `set_subtype_page`, `set_drop_page`;
  `get_product_analysis` = `product_price_history`, `boosters::product_expected_value`,
  `product_opening` (REST still mints the seed and owns the seedless `no-store`),
  `product_container_list`; `list_holdings` = `collection::owned_list_page` /
  `wishlist::wanted_list_page`; `get_holdings_analysis` = `collection::summary` /
  `wishlist::summary` over `resolve_set_scope`, `owned_sets` / `wanted_sets`,
  `owned_drop_page` / `wanted_drop_page` and `owned_subtype_page` / `wanted_subtype_page`
  (`set_drops` / `set_subtypes`), `owned_product_sets` / `wanted_product_sets`
  (`product_sets` — sealed copies, never cards), `collection::missing_in_set_page`
  (`set_missing` — collection only, by `handle` too; § Collection and wish list) and, on the
  `sets` kind's collection rows for that page's ≤50 sets only, `missing_totals_by_set`
  (`missing_cards` / `missing_value_usd`, `null` on the wish list and for a set with no
  `card_sets` row — the core leaves such a code out, as `set_missing` 404s it), with the bulk cutoff (`bulk_max_cents`)
  resolved through REST's own `resolve_bulk_threshold_cents`, and the
  cached-body cores `breakdown_body` (both twins), `value_history_body`, `value_change_body`,
  `movers_body` (the `analytics_cache` bytes, never a recompute — decoded through private
  mirrors in `holdings_analysis/project.rs`, so a change to those DTOs' kept fields keeps them
  in step, like the suggestions mirror below); `import_collection` = `collection::file_import_for`
  (pasted content, inline; a preview `file_import_preview_for`) or `start_import_for` (a link,
  a background job), `get_import_job` =
  `import_job_for`; `export_holdings` (text / names) and `get_buy_list` (wish list) forward
  `list_holdings`' own order and held-copy inputs (`holdings_list::HeldListOptions` — one
  vocabulary onto the REST `ListParams`, checked by the listing's own `sort_spec` /
  `copy_filter` before the rate charge); `export_holdings` = `collection_cards_export_statement` /
  `wishlist_cards_export_statement` paged by `card_export::holdings_export_page`, or
  `collection_csv_rows` + `build_collection_csv`; `import_deck` = `import_deck_for`'s two halves, `decks::plan_deck_import`
  then `finish_deck_import` (a preview runs the second in its transaction);
  `export_deck` = `deck_export_rows` + `render_deck_export` (after `load_deck`);
  `compare_decks` = `diff_decks_for`'s steps (both decks `load_deck`ed, base first) with each
  side read by `deck_detail` — or, with `snapshot_id` / `other_snapshot_id`, by
  `snapshots::load_snapshot` + `snapshot_deck_detail` (a snapshot only ever of that side's own
  deck: another deck's is "snapshot not found"; the tool has no public or precon side) — then the
  one `diff_decks` fold; `list_deck_snapshots` / `snapshot_deck` / `restore_deck_snapshot` /
  `delete_deck_snapshot` = `list_deck_snapshots` / `take_deck_snapshot` /
  `restore_deck_snapshot_on` / `delete_deck_snapshot` (after `load_deck`; the caps and the undo
  snapshot are the cores'), `get_needed_cards` = `needed_cards_for`, `get_buy_list` =
  `needed_buy_list_for` / `wishlist_buy_list_for` (both decks tools forward `demand` onto
  `NeededParams`; with a `precon`, `get_needed_cards` = `collection::buildable_precon_detail_for`
  and `get_buy_list` = `buildable_precon_buy_list_for`, the needed fold with the precon as the
  demand), `get_buildable_precons` = `collection::buildable_precons_body` (the REST ranking's
  cached bytes, decoded — never a recompute), `find_decks_with_card` = `decks_containing_for`,
  the binder tools = `binders::user_binders`, `load_binder` + `binder_detail` (owner),
  `binders_containing_for` (`AnyPrinting`), `fill_reservations_on`, `add_gaps_to_wishlist{,_in}`
  and, as `get_buy_list`'s `binder` source, `binder_gaps_buy_list_for` (§ Binders),
  `get_shared_cards` =
  `shared_cards_for` (its scope through the core's own `SharedScope::from_parts`, so both-filters
  / empty / over-cap lists are refused by one rule), `copy_deck` = `copy_deck_into_decks` (behind both REST copy routes,
  writing through `insert_deck_with_cards`); `get_deck_analysis`' `legality` kind =
  `owned_deck_legality`, its precon source the `precon_<kind>_for` cores
  (`handlers/precons/analysis.rs`), its public source `public_deck_<kind>_for`
  (`handlers/sharing/decks.rs`, taking a deck `load_public_deck` already resolved);
  `get_sharing` / `set_sharing` = `collection_visibility_for` / `set_collection_visibility_for`,
  the `wishlist_*` twins and `decks::set_deck_visibility_for` (after `load_deck` — `404` before
  the username `409`, as on REST); `get_public_profile` = `public_profile_for` +
  `public_decks_for`; `list_product_holdings` with a `handle` = `public_products_for` /
  `public_product_summary_for` and their `public_wishlist_*` twins; `list_price_alerts` =
  `handlers::alerts::alert_rows_for` + `build_alert_responses`, `create_price_alert` =
  `create_alert_for`, `update_price_alert` / `delete_price_alert` = `update_alert_for` /
  `delete_alert_for` after `load_alert`. Two of these are new cores with no REST route:
  `card_export::holdings_export_page` (the uncapped drain's two-phase read bounded to one page,
  for a one-body caller), `handlers::alerts::delivery_status_for` (below), and
  `collection::missing_in_set_page` / `missing_totals_by_set` (what a set lacks — § Collection
  and wish list).
  `get_catalog_info` = `decks::deck_formats_for` (`/formats`), `catalog::product_types` and
  `precons::precon_types` (the `types` halves of `/products/facets` and `/precons/facets`,
  split out of those handlers), and `catalog::ingest_status_for` (`/status`) — reported
  **without** its free-text `detail` — plus the sealed syncs' `ingest_state` rows (status and
  end time only; their stored versions are internal hashes) and the newest `as_of_date` of
  each price-history table (index-only through `(game, as_of_date, …)`). `get_account` reads
  the credential's own user row (`/api/auth/me`'s source) — username, `handle_of`, display
  currency, **never** the email, id or accent — and, for a non-USD user only, that currency's
  rate from `state.currency_rates.latest` (`/api/currencies`' cache; unavailable = a `null`
  rate and a quote-USD note, never a tool error). Account settings stay unwritable.
- **A deck is addressed by id and loaded first.** Every deck tool takes a `deck_id` (an
  integer in `1..=i32::MAX`, checked by `tools::resolve_deck_id`) and runs `decks::load_deck`
  (the caller's, this game's) before reading anything else; a deck that is not the caller's,
  another game's or unknown is the same `"deck not found"` tool error — never a different
  message, so no tool is an existence oracle.
- **Sections are addressed by name.** Names are unique per deck **exactly** (REST allows
  "Lands" beside "lands"); a lookup is exact first, then ASCII-case-insensitive only when
  that finds **one** — several case-insensitive matches and no exact one is the item's or
  call's "ambiguous" error naming them, never a guess (`tools::deck_sections::find_by_name`,
  the one rule every by-name tool and `get_deck`'s `section` filter read; an add/move never
  creates a third variant of an ambiguous name), the deck's sections loaded once per call.
  `create_deck_section` and `update_deck_section`'s `new_name` refuse a name another of the
  deck's sections has ignoring case (`DeckSections::check_new_name`), so MCP never makes
  such a pair. `add_deck_cards` / `move_deck_cards`
  (and `create_deck`'s `cards`) **create** a missing target section through
  `create_section_on` (`create_section_in`'s body — the REST create's cap, uniqueness and append
  position), with its
  maybeboard flag seeded by `decks::is_maybeboard_section_name` — the untyped-text rule
  § Decks describes — and report it in `created_sections` (`create_deck` has none: its
  `sections` lists the whole deck; deduped case-insensitively per call; a section-cap
  failure fails the call before any card is written — the sections created before it stay).
  With no `section`, an added card is filed by
  `deck_import::categorize::preset_section(type_line)`, else `Mainboard`
  (`deck_sections::FALLBACK_SECTION`).
  `remove_deck_cards` (and a move's `from_section`) **never creates**: an unknown name is a
  per-item error listing the deck's sections; omitted, the single section holding that exact
  printing is used, and none or several is a per-item error ("this card is not in this deck";
  several names them and asks for `section` / `from_section`). A move's named `from_section`
  must also **hold** the printing ("this card is not in the section 'X'"). A move's items
  apply in order: `tools::deck_move` dry-runs every item over copies of the sections and the
  holder map (each card's holding sections, loaded for every resolved card) as the earlier
  items leave them — a stand-in for each section still to create — and only an item that
  resolves there adds its `to_section` to the sections created; at apply time each source is
  resolved again against the live holder map, updated after every successful move. So one
  printing can be moved twice in a call, and a failed item never leaves an empty new section
  (only a concurrent edit or a failure inside the move core can). The command zone is the
  section named `Commander` — the tool descriptions say so, because that name is what `rules`
  reads a deck's commander, colours and legality off (in a format with a command zone; a
  Modern deck's `Commander` section is part of the deck, and its `commanders` list is empty).
- **Deck card changes are deltas through one core.** `add_deck_cards` / `remove_deck_cards`
  send every surviving item to `decks::adjust_deck_cards` in **one** call: one transaction,
  `touch_deck` **first** (the write that serialises every mutation of the deck's card rows,
  as in `set_deck_card` / `move_deck_card`), then per item read-inside-the-transaction,
  floor each count at zero, both zero deletes the row (removing an absent row writes nothing
  and reports 0/0), a result over `MAX_CARD_QUANTITY` rolls the whole batch back (the tool
  fails whole with the core's message). Two items naming the same `(card, section)` compose.
  The tools report the resulting **absolute** counts in that section; no tool sets one. A
  move is the REST move core per item, **one transaction per item** — the whole row
  (regular + foil) merged into the target row; a core failure on one item ("card not in that
  section") is that item's `error`, the others still apply.
- **No deck tool call is atomic as a whole.** Only the card deltas of one add/remove call are
  one transaction. Missing target sections are created (each its own write) **before** the
  card write, and `create_deck` creates the deck (`create_deck_for` /
  `copy_precon_into_decks`, each committing on its own) **before** its `cards` are applied — a
  later failure leaves the created sections / the deck in place and the call reports the
  error (for `create_deck`, a message naming the deck and its `deck_id` that says to use
  `add_deck_cards` on it, not `create_deck` again — a retry would make a second deck). Everything that can be checked without the DB (every cap, every length) is checked
  before the first write. Only a **preview** runs a call's steps in one transaction (the one
  it rolls back, above); the real call still commits step by step.
- **`create_deck` with `from_precon` is the precon copy.** It goes through
  `copy_precon_into_decks` — the REST precon copy's body, so the `insert_deck_with_cards`
  seam, the deck cap and § Preconstructed decks' board → section decision (`Commander` /
  `Sideboard` / `preset_section`) and finish fold are stated once — with `name` as the only
  override (validated by the deck-name rule). A **non-blank** `format` or `description`
  alongside `from_precon` is refused whole, nothing written (the copy takes the precon's;
  change them with `update_deck`); a blank one counts as absent, like every optional string
  argument outside `update_deck`. A `cards` list is validated against the caps **before** the deck is
  created, then applied through exactly the `add_deck_cards` path. A `folder_id` alongside
  `from_precon` is refused whole too (a precon copy starts in no folder; file it afterwards
  with `move_deck_to_folder`); without `from_precon` it goes to `create_deck_for`, which
  proves the folder is the caller's.
- **`create_deck` with `from_opening` is the REST save of a simulated opening** (issue #763,
  `decks::deck_from_opening_for`, § Decks): exactly one source per call — `from_precon` and
  `from_opening` together refuse the call, nothing written (no new tool for it). The seed is required in the schema; a non-blank
  `format` / `description` or a `folder_id` beside it is refused whole (a pool is format-less,
  its description records the run, and it starts loose). It charges Import in-tool (above), and
  its description keeps `DECK_CONFIRMATION` while saying the pool is **one simulated opening,
  not a real copy, of cards the user does not own** (and what `add_deck_to_collection` would do
  to it); the output carries the REST `DeckOpeningSummary` — `note` and the run's `caveats`.
- **The section tools are the REST section cores, by name, and never create a section
  they were not asked to.** Only `create_deck_section` creates one (`create_section_in` — the
  REST create's cap, uniqueness and append position; an omitted `is_maybeboard` is seeded by
  `is_maybeboard_section_name`, as for an add/move-created section; a given one wins over the
  name — a section's name never makes it a maybeboard, so `update_deck_section`'s rename
  changes only the command-zone / sideboard meaning, and its description says to set
  `is_maybeboard` explicitly when renaming to or from a maybeboard name); `update_deck_section`,
  `delete_deck_section` and `reorder_deck_sections` resolve every name through
  `deck_sections::find_by_name` and an unknown one is the whole call's `isError`, listing the
  deck's sections. `update_deck_section` takes at least one of `new_name`, `is_maybeboard`,
  `position` (0–10000 over MCP, `MAX_SECTION_POSITION`; REST takes any `i32`; only that
  section moves). `delete_deck_section` re-files the section's cards into the **fallback** —
  `delete_section_in`'s own rule, the deck's first other section in display order (lowest
  `position`, ties lowest id), whatever its name or maybeboard flag — merged with rows of the
  same printing already there; the tool restates that rule only to report `moved_to`
  (`DeckSections::fallback_for`, read before the delete), never to decide it, and the last
  section is the core's `409`. `reorder_deck_sections` must name every section of the deck
  exactly once (`DeckSections::resolve_order` — an unknown, repeated or missing name refuses
  the call, nothing written) before `reorder_sections_in` numbers them `0..n` in one
  transaction. Every answer carries the deck's sections as they now stand, each
  `SectionSummary` with its `position`.
- **The folder tools are the REST folder cores.** A folder is addressed by `folder_id`
  (`1..=i32::MAX`, `tools::resolve_folder_id`); one that is not the caller's, another game's
  or unknown is the core's one `"folder not found"`, and `move_deck_to_folder` runs
  `load_deck` **first**, so someone else's deck is `"deck not found"` whatever the folder —
  neither is an existence oracle. Deleting a folder keeps its decks (the FK's
  `ON DELETE SET NULL` unfiles them; the tool reports `decks_unfiled`); an omitted
  `folder_id` on `move_deck_to_folder` unfiles the deck. `DeckSummary` carries the deck's
  `folder_id` (`null` = none).
- **A printing swap is per item, each its own transaction.** `change_deck_card_printings`
  sends each item to `change_deck_card_printing_on` (the REST printing-change core:
  `touch_deck` first, the same-card check — same `oracle_id`, or the same name when neither
  has one; `shared::lookup::require_same_card`, shared with the holdings move — before any write, regular and foil counts preserved, a row of the new printing
  already in the section merged into, counts summed). The call is not atomic: one item's
  failure (an unknown id, a card not in the section, a different card) is that item's
  `error` and the others still apply. The source section follows the removal rule — a named
  `section` must exist **and** hold the printing, an omitted one is the single section
  holding it — resolved against a holder map updated after each successful swap, so a
  printing swapped in by one item can be swapped again by a later one. It never creates a
  section.
- **`get_deck_analysis` keeps every caveat the REST reads carry.** One tool with a `kind`
  (`stats | odds | legality | mana | roles | bracket | tokens | combos | pricing | suggestions |
  goldfish`) and exactly one **source** (`tools/deck_analysis/source.rs`): one of the user's
  decks (`deck_id`), someone's public deck (`deck_id` + `handle`, resolved by
  `load_public_deck` and held to the call's `game`) or a precon (`precon`, a slug). Each
  source serves exactly the kinds its REST surface does — a public deck no `suggestions` (it
  reads the caller's collection), a precon neither `suggestions` nor `pricing` — refused with
  the reason and the source's kinds (`Source::supports`; a new kind goes into `ALL_KINDS` and
  each source's REST surface together, or is excluded there). `card` belongs to `stats`,
  `cards_seen` (1–30) to `stats` and `odds`; `conditions` (1–4 structured conditions — the
  REST grammar's as JSON, built into the core's own `DeckOddsCondition`s and checked by the
  core's own `validate_conditions` before the charge) to `odds` alone, which requires it; `seed` (0–4294967295) / `mulligans` (0–6) / `bottom` (card ids, at most
  one per mulligan) / `draws` (0–100) / `opening` (0–40) to `goldfish`; `sections` (names,
  resolved like every deck tool's — a deck's only after the deck is proven readable, a
  precon's against its fixed `Command zone` / `Deck` / `Sideboard` — unknown = refused) to
  `stats`, `odds` and `goldfish`; `page` to `pricing` — every input the kind's REST read takes reaches its core, and an
  input given with another kind refuses the call. The answer is
  `{ deck_id?, handle?, precon?, kind, <kind>: … }`, a compact projection (`tools/deck_analysis/`) of the REST
  DTO that drops presentation-only fields and full card payloads (cards become `CardLine`s)
  but never a caveat: a `null` stays `null` (unknown, never zero or `[]`), the bracket stays
  a floor (2, 3, 4 or 5) with a static note, carries `rules_as_of`/`rules_source`, and is `null` off Commander, `odds` keeps `is_floor`
  (per condition and overall) and its `caveats` (the role floor, the command zone), combos keep
  `available: false` ≠ "no combos", mana keeps its `caveats` and `unchecked_count`, pricing's
  `total_usd` is the deck's value, the goldfish echoes its seed, and every capped list keeps
  its exact count beside it with `truncated` (`MAX_LISTED_NAMES` 20, `MAX_LISTED_CARDS` 25,
  `MAX_LISTED_TOKENS` 50 with 10 sources each, `MAX_LISTED_COMBOS` 25 per list with text cut
  to 400 characters) — except pricing's rows, which page instead (`MAX_LISTED_PRICE_LINES`
  50 a page, `page` / `has_more`, `line_count` exact, the totals and `swappable_count` the
  whole deck's on every page) so every row's cheapest printing is reachable. `suggestions` reads the very
  `analytics_cache` memo the REST read stores (`owned_deck_suggestions_body` answers the
  serialised body) and parses it through a private mirror of the `DeckSuggestions` wire
  shape, so a change to that DTO's kept fields must keep `tools/deck_analysis/suggestions.rs`
  in step. The `legality` kind and `get_deck`'s embedded `legality` are **one** projection
  (`deck_analysis::legality_summary`, i.e. `project::legality`) over the same verdict — `null`
  when the format is not tracked, never "illegal" — and a test pins the two equal for one deck.
- **The stricter rate classes are charged in the tool.** A tool doing the work of a REST
  route that `UserRoute::from_path` puts in a stricter class charges that class through the
  one tool seam `tools/rate.rs` (a `Budget` per kind of work over
  `ratelimit::charge_user_class`, § Auth, email, API keys and rate limiting).
  `StricterClass::Analytics`: `get_deck_analysis` (`ANALYSIS` — every source and kind; the
  precon and public-deck REST mirrors are anonymous per-IP reads, but over MCP the same fold
  would otherwise run uncached at the General rate), `get_holdings_analysis` (`HOLDINGS_ANALYSIS`
  — only `breakdown`, `value_history`, `value_change`, `movers`, the kinds whose routes are
  Analytics; `summary`, `sets`, `set_drops`, `set_subtypes` and `product_sets` are General as
  on REST), `get_buy_list` (`BUY_LIST` — both REST
  buy lists are Analytics; its `precon` and `binder` sources too), `get_shared_cards` (`SHARED_CARDS` —
  `…/shared-cards` is Analytics, while the `get_needed_cards` list it sits beside is General, as
  on REST), `get_buildable_precons` and `get_needed_cards` **with a `precon`** (`BUILDABLE` —
  the `…/buildable/…` routes are Analytics; the same tool without `precon` stays General) and `export_holdings` (`HOLDINGS_EXPORT` — every page, as every REST
  export request is charged). `StricterClass::Import`: `add_deck_to_collection`
  (`COLLECTION_ADD`, every source), `import_collection` (`COLLECTION_IMPORT`, both sources — REST
  charges `/import`, `/import/csv` and `/import/text` alike), `import_deck` (`DECK_IMPORT`) and
  `create_deck` **with `from_opening`** (`OPENING_DECK` — the REST `…/from-opening` save is
  Import; `create_deck` otherwise, `from_precon` included, matches General routes and charges
  nothing), `print_card` and `print_slip` (`PRINT` — the REST card and slip prints are Import; the other
  printer tools, `print_test_page` and `cancel_print_job` included, match General routes and
  charge nothing) and the binder gap writes `fill_binder_gaps` (`BINDER_FILL`) and
  `add_binder_gaps_to_wish_list` (`BINDER_WISHLIST`), previews included — the REST
  `…/reservations/{fill,wishlist}` are Import; the binder reads match General routes and
  charge nothing.
  `get_import_job`, `export_deck`, `copy_deck` and the deck reads match General routes and
  charge nothing. The charge comes after the
  argument-shape checks, before `load_deck` or any other DB work — so a refused call is
  `isError` in one shape (what is limited, the per-minute budget and that the app shares it,
  that nothing was computed / added, and the whole seconds to wait — the limiter's floored
  `Retry-After` plus one, so waiting what it says is always enough; REST's header is unchanged) and computes or writes
  nothing, and the budget is the REST routes' own, shared both ways. The figure in that
  refusal and in every charging tool's description (`Budget::sentence`) is read off the
  class's own quota (`StricterClass::per_minute`), so none restates 30 or 10. Like REST, a
  charged call that then fails (an unknown deck, the replace wipe guard) has spent its unit.
  Every other tool rides only the General bucket — the public `handle` reads included: they
  are REST's per-IP public class there, but `/api/mcp` is authenticated and already behind
  `IpRoute::Mcp` and the per-user General bucket.
- **`add_deck_to_collection` is the REST add-to-collection.** Exactly one of `deck_id` (the
  caller's deck, after `load_deck`; with a `handle`, that player's public deck, after
  `public_handle::public_deck` — the REST public route's `load_public_deck`, held to the
  call's `game`; either way the deck proper plus its sideboard, maybeboards skipped, into the
  **caller's** collection) or `precon` (a slug, every board) — both or neither refuses the
  call. It goes through
  `add_rows_to_collection` → `collection_import::merge_holdings` (§ Decks), so it is
  **additive and not idempotent**: a second call adds every card again, which its
  description and confirmation sentence say. So every read the answer needs (the deck's
  `DeckRef`, the precon's name) happens **before** the merge — a read failing after it would
  report an error for cards already added, and a retry would add them twice.
- **Sealed-product holdings are counted in sealed copies, never cards.**
  `get_product_holdings` / `list_product_holdings` / `add_products` / `remove_products`
  report a product's regular and foil sealed-copy counts; every output carries the static
  `note` (`tools::product_holdings::NOTE`) saying the counts are sealed copies, never the
  cards inside, and adding a product never adds its cards (that is `add_cards` with
  `get_product`'s ids, or `add_deck_to_collection`). The writes are signed deltas through
  `adjust_product_holding` — saturating at zero, both counts zero deletes the row, one call
  per item (an unknown `product_id` is that item's error), each item answering its
  resulting counts (no "changed" flag, as with the card tools — the core's `wrote` is true
  for an UPDATE that moved no count); no tool sets an absolute count.
- **`get_product` keeps the sealed wording rule.** § Sealed products applies to the tool as
  to the page: only `contains` is a guarantee; `exclusive` / `booster` are a pull pool and
  `variable` "may be included"; a section's count is named `distinct_cards` (never a count of
  a copy's cards) and card entries carry no quantities; every response carries the static
  `note` (`tools::products::NOTE`, pinned by a unit test) saying so, and the description
  states the same rule. Exact counts for a deck product
  come from `get_precon` (its `precons` list). `section` defaults to `contains` only without
  `component`: a `component` alone pages the **whole** component (`product_cards_page` with
  `section: None`, as REST's `?component=`), echoing `cards.section: null`, and every item
  carries its `membership`, so a may-be-included card is listed but never read as contents.
  A card `query` narrows the section list and the page alike, and the page's own count is
  `cards.distinct_cards` (distinct matching cards, never a copy's count).
  The same rule binds `get_card`'s `products` section (`PRODUCTS_NOTE`) and
  `get_product_analysis`, which renames the booster expectations (`expected_cards_per_pack`,
  `expected_picks`, `packs_per_copy`, `ev_usd_per_pack` / `ev_usd_per_copy`) so none reads as a
  count of a copy's cards, keeps the server's `caveats`, and words `/open` as one simulated
  opening (`OPEN_NOTE`) and the EV as an average (`EV_NOTE`); `/ev`'s `{ data: null }` is
  `available: false` with a reason, never an error.
- **A `handle` reads only what its owner made public, through one seam.** Every tool taking
  a `handle` (`get_holdings`, `list_holdings`, `get_holdings_analysis`, `list_product_holdings`, `list_decks`,
  `get_deck`, `get_deck_analysis`, `copy_deck`, `add_deck_to_collection`,
  `get_public_profile`) validates it with **one** helper and **one** length cap derived from
  the app's username limit (`mcp/tools/public_handle.rs`: `public_handle`, `MAX_HANDLE_CHARS`
  = `MAX_USERNAME_LEN` + `-` + the digits of `MAX_DISCRIMINATOR` = 25), and reads only
  through `handlers::sharing`'s own resolvers and visibility gates (`require_public_handle` /
  `require_public_wishlist_handle`, the `public_*_for` cores, `load_public_deck`) — never a
  query of its own, so a flag added to a public route binds the tool too. An unknown handle, a
  malformed one and a private list or deck are **indistinguishable**: one message per surface
  (`not_public` / `public_list_owner`, mapping the cores' `404` — "no public collection / wish
  list / decks / profile found for …", the same whichever tool reads the list) and the one
  `"deck not found"` for every deck tool (`public_deck`), which also answers a public deck of
  another `game`. A new handle-taking tool goes through these helpers, never a cap or message of
  its own. A foreign deck's `folder_id` is never reported and
  its links are the public pages (`Links::public_*_page`). A write (`copy_deck`,
  `add_deck_to_collection`) only ever writes to the **caller's** rows.
- **Imports and exports keep the REST pipelines' rules.** `import_collection` sends pasted
  content through the same sniffing body as `/import/csv` and `/import/text` (Mythic →
  ManaBox → Archidekt → Moxfield → text list, § Collection import) and a link through the
  REST job queue; every collection import is one-off, replace mode keeps its wipe guard, a link
  job is polled with `get_import_job` (owner- and game-scoped, in process memory — lost on
  restart — and gone 15 minutes after it finishes; foreign, unknown and expired are one "import
  job not found"). A REST input that the route would silently ignore (a `provider` beside
  pasted collection content, a `name` / `format` beside a deck `url`) is refused instead, so
  the confirmation matches what happens. `import_deck` is the sibling `deck_import/` pipeline
  (2000-row cap) and only ever creates a deck. The exports are **pages**, never a stream:
  `export_holdings` reads one page through `holdings_export_page` (the drain's two-phase read —
  never holding a connection while anything but the DB is awaited, § External ids, shopping
  lists and exports), `export_deck` slices the REST deck export's rows; each page imports on
  its own (a CSV page repeats its header, a deck text page restates its section), `filename` is
  the REST download's with `-part-{page}` when paged, and paging is by offset over a fresh
  read, so an edit between pages can shift rows.
- **`get_buy_list`'s Mass Entry link mirrors the SPA's.** `mcp/tools/buy_list.rs` `mass_entry`
  rebuilds `web/src/lib/bulkBuy.ts`' TCGplayer link (`TCGPLAYER_MASS_ENTRY_URL`, the row
  format, `encodeURIComponent`, the `||` join, `productline=Magic`, the 7000-character
  `MASS_ENTRY_URL_BUDGET`) over the whole ≤ 500-row list — a change to that file's link format,
  budget or product lines must be made in both. The rows are the REST buy lists' (the deck list
  reuses the `needed_rows` fold).
- **`set_sharing` is the REST visibility toggles, and publishing is confirm-first.** It sends
  only the `public` flag (the display preferences are untouched), a deck through
  `set_deck_visibility_for` after `load_deck` (`"deck not found"` before the username check),
  and the cores' username-first `409` comes back naming account settings — no tool can set a
  username. It is annotated destructive and its confirmation names the public URL.
- **Price-alert rules only; channels never.** The four alert tools ride the REST cores
  (`alert_rows_for` + `build_alert_responses`, `create_alert_for`, `update_alert_for` /
  `delete_alert_for` after `load_alert` — foreign, other-game and unknown are one "alert not
  found"), so the validators, the 500-alert cap and the re-arm on a finish / direction /
  threshold change hold unchanged. No tool reads or writes `alert_channels` beyond
  `handlers::alerts::delivery_status_for`, which returns **booleans only** (enabled **and** configured)
  and never the row: no webhook URL, bot token, chat id or email address may appear in a tool
  result or log (`security_tests::mcp_alerts` pins it). Three places decide whether a channel
  delivers — `notifications::deliver_to_user`, `handlers::alerts::test_alert_channels` and
  `delivery_status_for` — and they must stay in step.
- **The play tools seat the assistant, never the user, and see only its seat.** Five tools
  (`mcp/tools/play/`, one concern per file): `join_play_room`, `load_play_deck`,
  `get_play_table` (the one read), `play_action` and `leave_play_room` — over the play
  handlers' own cores (`assistant::join_as_assistant_for` / `assistant_seat_for`,
  `seats::load_seat_deck_for` / `set_seat_ready_for` / `remove_seat_for`, and the registry's
  `apply_for_caller` / `apply_batch_for_caller` / `read_for` / `wait_for_change`), so every rule of § Tools: the online
  table holds. **(1) The seat is the account's.** A tool resolves *room code → the caller's
  assistant seat*, re-checking on **every** call that the caller still hosts the room or holds
  a seat in it (`assistant::at_the_table`, the join's own predicate); an unknown code, a room
  the caller is not (or no longer) at and a room where the caller has no assistant seat are
  one "room not found" (no existence oracle), and no seat token ever reaches the model.
  **(2) Hidden information — and its limit.** `get_play_table` and `play_action` answer
  `view::snapshot_for` with the **assistant seat** as viewer — never the user's seat although
  the credential is the user's, never a `RoomState` — projected by `tools/play/view.rs`, which
  reads only the view (a card the snapshot did not carry cannot be named — another seat's hand
  is what it revealed or showed to the assistant's seat, marked `revealed` / `shown_to`); a peek
  (`look_top` / `search_library`) is in the asking call's answer and goes to no socket. The
  slim `detail: "summary"` answer of both tools (`tools/play/summary.rs`, `PlayTableSummary`)
  obeys the same rule: its turn, seat headers and log come from that same snapshot, and after a
  move its `changed_cards` / `removed_card_ids` come from the assistant seat's **own patch** of
  that move — `view::patch_for(state, &changes, Some(actor))`, the per-viewer filter the
  sockets get, built inside `apply_for_caller` under the table lock and returned in its
  `CallerMove` — never from a `RoomState` in the tool (a changed card the seat may no longer
  see is a removed id, never a card). After a batch they are the **net** effect: the applied
  moves' own patches folded in order (`summary::fold_patches` — a later patch's card replaces
  the earlier view and leaves the removed set, a later removed id leaves the changed cards),
  so a drawn card put back on top is a removed id and a card touched twice is listed once, as
  its last patch showed it. A face-down card in exile is therefore a nameless "face-down card"
  to the assistant unless the assistant seat is its `visible_to` (the projection's
  `PlayCard.visible_to` says who may look either way), and a re-minted card is its old id in
  `removed_card_ids` (only when the assistant's view held it) and its new one in
  `changed_cards` (only when it may see the card — never in `removed_card_ids`); a later move
  of the same batch naming the old id is refused `no_such_card`, the batch stopping there.
  `security_tests::mcp_play` checks the assistant's answer against the table in the clear (no
  id or name from the user's hand or any library), and `security_tests::mcp_play_sideboard` the
  same for the user's **sideboard** (a count in the table, the summary and a move's own patch;
  the assistant's own sideboard is listed to it with ids, a batch moves its own both ways, and
  a batch naming the user's sideboard card answers exactly as one naming a made-up id — the
  first move refused: the same `isError`, nothing changed; later: the same `applied` /
  `refused`, the moves before it kept, none after — and a sealed deck's sideboard is part of
  the sealed deck — the seal is by deck id). **Away from the table, the deck seal.** The
  assistant plays on the user's own credential, which could otherwise read the list in the
  user's seat (and subtract what is visible to learn the multiset of their hand + library), so
  every deck loaded at **another** seat of a room where the caller has an assistant seat is
  sealed while that room is a lobby or playing — not finished (the live table's status is read
  first, so a finish lifts it at once, not a sweep later), not closed (closing deletes the
  seats), with activity in the last `SEAL_IDLE_LIMIT` (12 h of `updated_at`) — and the
  assistant's **own** seat's deck never (a mirror match: the other seat's wins, so the deck is
  sealed) — and no longer once the caller's assistant seat is **out of the game** in the live
  table (conceded or eliminated; `registry::seal_lifted_in_memory`, under the table lock; a room
  not in memory keeps to its row, still sealed, until a `get_play_table` hydrates it).
  **Leaving doesn't lift it:** `leave_play_room` first writes a *tombstone*
  (`play_assistant_tombstones`, `seal::leave_tombstone`, m..095) that keeps the room's other
  decks sealed for the account while the room is still a **lobby** — it lifts when the room
  closes (FK cascade), idles past the limit, or starts without the assistant (a started game
  can't be joined); a re-join deletes it in the join's transaction, and the account's own seat
  leaving clears it. A human removing the assistant seat (a host's REST kick, the cascade of
  the account's own seat) writes none. The rule is `handlers::tools::play::seal::sealed_decks_for` (two index seeks —
  `idx_play_seats_assistant_user`, `idx_play_assistant_tombstones_user` — for the common empty
  answer); the enforcement
  is `mcp::seal::DeckSeal`, resolved **once per call** by `server.rs` (every tool call and
  resource read, before anything runs; a failed lookup fails the call) and carried in
  `ToolContext.seal`. It is enforced at exactly three seams: **(a)** the dispatch walks the
  call's raw arguments at any depth for every key in `DECK_ARGUMENTS` (`deck_id`,
  `other_deck_id`, `deck_ids`; numeric strings too) and refuses the whole call — reads, writes,
  previews, `load_play_deck` and the life tools alike — and `resources/read` checks the URI's
  id the same way; **(b)** the listings (`list_decks`, `get_public_profile`, the resources list
  via `list_decks`' core) build every row through `DeckSummary::listed_for(seal)`, which turns a
  sealed deck into `ListedDeck::InPlay` — id, name, format, visibility, `updated_at`, url,
  folder, `in_play: true`, `room_code`; never card count, colours, commanders, value or
  description; **(c)** the folds across the caller's decks: `find_decks_with_card` drops the
  caller's sealed decks and lists them in `not_searched` **whatever the card** (so the answer
  says nothing about them), and `get_needed_cards` / `get_buy_list` from the decks (any scope —
  a scoped deck's share is computed against every deck) and `get_shared_cards` over all decks
  or a folder refuse through `DeckSeal::check_fold` before their rate charge. The refusal is
  an `isError` (a JSON-RPC error for `resources/read`) saying the deck "is in play against
  you" at that table and readable when the game ends — never "not found" (the table's
  `deck_name` already told the assistant it exists). It covers every credential `/api/mcp`
  takes (MCP-audience `tcgo_` tokens and `tcgl_` keys); REST and the SPA never consult it. It
  seals by deck **id** regardless of owner, so another player's public deck at the table is
  sealed against the `handle` reads too. **Pins:** `server`'s
  `every_deck_a_tool_can_address_is_one_the_seal_reads` walks every tool's input schema and
  fails on a deck-ish property outside `DECK_ARGUMENTS` (a snapshot only ever beside its
  deck); `security_tests::mcp_play_seal` classifies **every** tool in `tool_list()` (a new one
  panics the walk until classified), calls each deck-naming one with its real deck argument
  (checked against its schema) during a game and after an MCP leave, and re-runs the whole
  walk after each way the seal lifts (game finished, assistant out of a three-seat game, room
  closed with and without a tombstone, a host's kick, a game started without the assistant,
  the user's seat swapped to a precon, idle past the limit); a swap to another deck moves the
  seal (the walk on the new deck). **Limits, stated:** a precon or pasted list at a seat names no account deck and is
  not sealed (a precon is public anyway) — `join_play_room`'s and `get_play_table`'s
  descriptions ask the assistant not to look one up; a copy, an outside list (an Archidekt link) or anything read before the seal took effect
  is not the sealed deck; an abandoned mid-game room stops sealing after 12 h idle (the host can
  lift it at once by closing the room); in a game of three or more the seal holds until the
  assistant's seat is out or the game ends. `get_play_table`'s description states exactly this
  (pinned by test; the server instructions only point at it), and the consent text says the decks in play
  are held back. **(3) One choke point.** A move is
  `registry::apply_for_caller`, the body `apply_action` runs (`apply_and_fan_out`): one
  version, a per-viewer patch to every socket; a move the engine refuses changes nothing (not
  even presence). **A batch is that choke point, several times, under one lock.**
  `play_action`'s `actions` (1–`MAX_BATCH_ACTIONS` = 20 — the cap on one call; exactly
  one of `action` / `actions`, else refused with nothing applied) is
  `registry::apply_batch_for_caller` (`registry/batch.rs`; `apply_for_caller` is its batch of
  one): the table lock taken **once**, the handle re-validated by `adopt` as for one move,
  then each move through `apply_and_fan_out` **in order** — each its own version, log line and
  per-viewer patch to every socket, so neither the engine nor the sockets see anything new —
  **stopping at the first move the engine refuses, the moves before it kept** (the engine is
  not transactional; a batch is not atomic, like the deck tools). Presence is marked once,
  after the moves, and only when one was accepted, so a batch whose **first** move is refused
  changes nothing and is an `isError` (for the `actions` form saying the first move was
  refused and nothing was changed; the single form's message unchanged); a batch stopped later is
  a normal answer with `applied` and `refused: { index, error }` (the moves from `index` on
  were not made) — those two fields only on the `actions` form, so a single move's answer is
  unchanged. Every move is checked by `offered` and a peek (`look_top` / `search_library`) may
  only be the **last** move, both before anything is applied (what follows a peek depends on
  what it shows, and an answer carries one peek under one cap); the answer's log window grows
  by one line per move beyond the first. **The rate is the socket's.** The HTTP limiters charge a
  call, not a move, so each assistant seat carries the socket's own bucket (`handlers/tools/play/bucket.rs`,
  20/s, burst 40; one per seat on the live `Room`, in memory only — a room back from eviction
  starts it full): under the table lock, after `adopt` and before anything is applied, the call
  takes one token per move for the whole batch (`take_n`, all or nothing) — a single move is a
  batch of one — and when it can't, the call is refused whole (`CallerError::TooFast`, "too many
  moves at once at this table", never an engine refusal, never a partial batch). Batching
  saves round trips, never rate. **(4) The input mirrors `Action`.**
  `play_action`'s `action` (and each of `actions`) is `PlayAction`, the engine enum's tags and fields with
  assistant-facing docs and a defaulted `count` (`create_token`'s; `roll`'s `count`, a
  `random_card`'s `cards` and a `random_player`'s `opponent` stay absent / `false` exactly as
  on the socket, and `random_card`'s `zone` is narrowed to `graveyard` / `exile` in the schema —
  the same JSON either way; a random result is the table's draw, allowed anywhere in a batch
  like `roll` always was, the description telling the assistant that it learns the result only
  from the answer, so a move depending on it goes in the next call); an omitted `x`/`y` passes through as absent
  (never a made-up centre) so the engine's auto-layout files the card into its type's row —
  the descriptions tell the assistant to omit them; the conversion is an exhaustive
  `match`, `action::offered` is an exhaustive `match` over `Action` (checked at run time
  too), and a test pins every offered tag through serde both ways (46 of them — every engine
  tag but the three below, the many-card `move_cards` / `tap_cards` / `counter_cards`,
  `redraw_hand` and `give_control` included — and the `{ from_top: n }` placement), checking
  them against the tags of the engine's own derived declaration so an offered action with no
  twin fails it (`every_offered_engine_action_has_a_twin_in_the_mirror`); a key a move does
  not list is refused (`deny_unknown_fields`, § dispatch seam above) — `set_active` / `end_game`
  (the host's; an assistant seat never is) and `set_position` (a screen drag) are never
  offered. A seat's revealed library top is public, so the table answer carries it as cards
  (`PlaySeat::library_top`, top first, shed like the other cards and, as a last resort, cut
  from its bottom with a "seat N's revealed library top: K of M cards shown" note) and the
  summary as ids (`PlaySeatHeader::library_top`, dropped with a counted note only once the
  log is gone and the budget still does not hold). **(5) No push, so a bounded wait.** `get_play_table`'s `wait_seconds` (≤ 45,
  over is refused, never clamped — `MAX_WAIT_SECONDS`) waits on the room's change notifier,
  holding no database connection and no lock, until its `wait_until` holds
  (`registry::WaitUntil`, one loop for both): `change` (the default) — the table's version
  differs from `since_version`; `your_turn` — the assistant's seat is the active seat, the
  game is no longer `playing`, the seat is out of the game, or a `chat` line from **another**
  seat has an id above the baseline (`after_log_id`, else the newest log id when the wait
  began; the assistant's own chat and every ordinary move keep it waiting), and it answers at
  once when that already holds — and when its first look finds a table but the caller named
  **neither** `after_log_id` nor `since_version` (it hasn't read this table: the host may have
  started between its lobby read and the wait, and the opening hand must not be slept
  through). Once the game is finished or the seat is out it answers at once every time, so
  `get_play_table`'s description tells the assistant to stop waiting then (or wait on
  `change` if the user wants it watching). In a lobby either mode ends on any lobby change and on the
  start (a `your_turn` wait that began in the lobby ends on the start, whoever goes first —
  the opening hand is to be looked at). The condition only decides *when*: it is judged under
  the table lock on what is public at the table (version, status, turn, the seat's `out`, chat
  lines), and the answer is the re-read through the view. It rides the per-user General bucket
  like every call: an idle `your_turn` wait costs one call per 45 s, but a `change` wait costs
  one call per move and a `your_turn` wait one per chat line. **One wait per assistant seat**
  (`Room::begin_wait`): a newer wait ends the older one at once, so a credential can park at
  most one request per room it plays in. A wait ends early — and the re-read then answers what
  is true — when the room is closed (`close_room` notifies; the re-read is "room not found"),
  evicted (the sweep notifies what it drops; the re-read hydrates the live table), or, in the
  lobby, on any change, a removed seat included. A wait in flight keeps the room from counting
  as idle. **The settle** (`settle_seconds`, ≤ `MAX_SETTLE_SECONDS` = 15, over is refused):
  once the condition holds on a table still `playing` with the seat in the game, the **same**
  wait (one slot, one receiver subscribed before the first look) goes on until the version has
  not changed for that long — each new version restarts the quiet — and never past the
  `wait_seconds` deadline, so 45 s stays the bound on one call; the game over, the seat out,
  the room closed or evicted and a newer wait still end it at once, and it never settles a wait
  that **began in the lobby** (either mode: the start answers at once) nor a `your_turn` wait on
  a table the caller named neither a version nor a log line of — both a table it hasn't seen,
  whose opening hand must not be slept through; a `change` wait past a stale `since_version`
  and a `your_turn` wait ended by the turn passing do settle (`registry/wait.rs`). The
  description's own-turn recipe names `since_version` (else the `change` wait is met at the
  first look and only sleeps the settle). It turns a burst of the user's small changes on the assistant's own
  turn into one answer. **(6) Presence** is lit by the assistant's first read or *accepted* move on a table
  that shows its seat absent — one `engine::set_connected` (`mark_present_locked`; after a move
  it is its own version and patch), only for a write-capable credential — and never dimmed
  (MCP has no disconnect); a lobby has no presence for it (the SPA shows a badge and no dot, on
  the lobby and on the table). **(7) Budgets are hard caps.** Before any cut, a card's rules
  text is given **once per distinct card face per table (or move summary)** (`view::TextOnce`: catalog id +
  face up, a name for a card with no catalog id; the first copy in reading order — seat by
  seat, revealed library top, hand, battlefield, command zone — carries it, later copies none; a move summary's
  changed cards too; a peek is separate and carries each of its cards' text), and **never for a basic land** (`decks::is_basic_land_type_line` on the
  face shown — table, summary and peek alike); `get_play_table`'s `card_text: false` answers the
  full table with no text at all — the caller's choice, not a cut, so no `omitted` note (no
  effect on `detail: "summary"`). `tools/play/view.rs` then sheds in a
  fixed order — rules text, older log, graveyard/exile contents, then every card's cost, type
  line and stats — and as a last resort cuts whole cards from the end of the longest lists
  (other seats' battlefields, then the assistant's, then command zones, revealed library tops,
  the other seats' revealed or shown hand cards and the assistant's own sideboard — its
  `sideboard_count` stays — the assistant's own hand last), each cut list named in `omitted` with "N
  of M cards shown" (at a budget barely above the seats themselves, those notes fold into one
  with the summed counts — still counted): a table read never exceeds `MAX_TABLE_BYTES` whatever
  the board — the table and the summary both carry the shared state (the monarch, the
  initiative, day/night, every seat's flags and player counters, `library_top` and
  `keeps_top_revealed`; counters and `commander_casts` on public-zone cards, a shown commander's
  casts on a revealed library top), and the cap tests pin it at its worst, all of it together
  (six seats × `MAX_PLAYER_COUNTERS` names, each the costliest legal one in JSON within both the
  character and the byte bound — `view::tests::worst_player_counters`, 16 `"` + 8 four-byte
  characters, 64 bytes escaped — beside a 30-card shown top per seat, a full sideboard count,
  every flag and designation). A peek has its own cap
  (`MAX_PEEK_BYTES`; costs, then catalog ids, then the cards past those that fit, keeping the
  top, with `total`), and `play_action` fits its table into what the peek left of
  `MAX_TABLE_BYTES`. The summary has caps of its own: `MAX_SUMMARY_BYTES` (8 KiB — chat is
  user text, so the oldest log lines go first, counted), and a move's summary with its changed
  cards `MAX_MOVE_SUMMARY_BYTES` (16 KiB, or less beside a peek: rules text, then costs / type
  lines / stats, then whole changed cards from the end, counted with a pointer to the full
  read); `after_log_id` (on `get_play_table` and on `play_action`, both details) lines cut by
  `log_entries` / the move's five (plus one per further move of a batch), by a later cut to fit, or no longer kept are counted in
  `omitted` — one note, recounted (`view::recount_missed`) after the last cut that drops log
  lines, so it states what the answer finally carries (log ids are consecutive, so the count
  is exact). The four writes
  are the confirmation carve-out above; none takes `preview`.
- **Errors.** A tool failure (validation, unknown card, a core's `AppError`) is a result with
  `isError: true` and the message (an `AppError::Internal` is logged and reported
  generically); JSON-RPC errors only for an unknown tool or arguments that do not
  deserialise (`-32602` — including an enum argument with an unknown value, such as
  `get_product`'s `section`, `search_precons`' `sort`, `get_deck_analysis`' `kind`, a
  holdings tool's `list` or the play tools' `wait_until` / `detail`, and a non-integer `deck_id` / `folder_id`), a bad prompt call
  (`-32602`) and a resource that is not the caller's deck (`-32002`, see below). Prompts and
  resources have no `isError` result, so a resource core's internal failure (`resources::list`
  / `read`) is JSON-RPC `-32603` (an `AppError::Internal` logged and reported generically), as
  is a failure to serialise the read's result; their handlers' "no principal" answer
  (`require_principal`, `-32600`) is defensive and unreachable — auth runs before JSON-RPC. No `unwrap`/`expect`/`panic!` on these paths.
- **Caps.** `search_cards` 1–20 queries of 1–200 characters and/or a `filter` of ≤ 1000
  characters (at least one of the two), `limit` 1–100 for one query or a filter alone (default
  25 for a listing — a filter with at most one query — else 5), 1–10 each with several
  queries, `page` 1–1000 (above 1 only with a filter and at most one query); every input in
  the card-search grammar (`search_cards`' `filter`, `list_holdings`' `query`,
  `export_holdings`' / `get_buy_list`'s `filter`, `get_product`'s card `query`) shares the one
  `tools::MAX_SEARCH_SYNTAX_CHARS` (1000 — under the compiler's own 4096-byte / 256-token /
  depth-64 bounds, which still apply), while plain name/substring inputs stay at 200;
  `list_printings` 60 printings a page (the requested one first), `page` 1–1000, `total` exact; `search_art_tags` / `search_oracle_tags` 1–20 queries of 1–100 characters, `limit` 1–25
  (descriptions cut to 200 characters); `search_keywords` 1–20 queries of 1–100 characters,
  `limit` 1–25 (default 3); `search_rules` 1–10 queries of 1–200 characters (≤ 32 words,
  the core search's caps), `limit` 1–20 hits per word query (default 5), the per-call text
  bound above; `list_releases` the core's window (≤ 366 days), at most 100 sets
  and 100 drops (the rest counted in `sets_omitted` / `secret_lair_drops_omitted`, with
  `sets_next_from` / `secret_lair_drops_next_from` = the first left-out entry's date, where a
  continuation call's `from` starts — a cut can split one day, so never the day after), at most
  10 precon and 8 product names per entry (exact counts beside them); `get_holdings` 1–100 ids;
  `add_cards`/`remove_cards` 1–50 items, quantity 1–100 per item; `change_card_printings`
  1–50 items, both ids ≤ 200, quantity 1–100 when given (omitted = every copy of the finish); `search_precons` /
  `search_products` `limit` 1–25, `page` 1–1000 (queries ≤ 200 characters); `get_precon` and `get_deck` at
  most 500 card rows (`tools::MAX_LIST_CARDS`, `truncated`); `list_decks` `limit` 1–100
  (default 100, `tools::decks::MAX_DECKS_LISTED`), `page` 1–1000, exact `total` + `has_more`
  (narrowed by its `query`, ≤ 200 characters, every word in the deck's name, and `folder_id`,
  the user's own decks only — refused with `handle` — both applied before the page cut); `add_deck_cards` /
  `remove_deck_cards` / `move_deck_cards` 1–100 items (`tools::deck_cards::MAX_DECK_ITEMS`;
  `create_deck`'s `cards` 0–100), quantity 1–100 (`MAX_ITEM_QUANTITY`), `card_id` ≤ 200
  (`MAX_CARD_ID_CHARS`); `get_product` one card page of 100 (`tools::products::CARD_PAGE_SIZE`), `page` 1–10000
  (`MAX_CARD_PAGE`), card `query` ≤ 1000, `dir` only with a `sort`; precon slugs and product ids ≤ 200, set codes ≤ 20, types ≤ 100;
  deck names 1–200, formats ≤ 50, descriptions ≤ 4000 (returned whole — `update_deck`
  replaces one whole — except cut to 200 characters in the deck listings `list_decks`,
  `get_public_profile` and `find_decks_with_card`, through the one `DeckSummary::listed`), section names ≤ 100 characters — in the precon, product and deck tools
  every length counts characters after trimming, a blank optional string counts as absent
  (except in `update_deck`: an empty `format` / `description` clears the field, a blank
  `name` is refused), and every cap is re-checked in the tool (the schema's bounds are documentation, not
  enforcement); folder names 1–100 (the core's `MAX_FOLDER_NAME`); `reorder_deck_sections`
  1–200 names (`MAX_REORDER_SECTIONS`, the core's per-deck section cap);
  `update_deck_section`'s `position` 0–10000; `change_deck_card_printings` 1–100 items with
  both ids ≤ 200; `get_deck_analysis` `card` ≤ 200, `cards_seen` 1–30 (the stats read's
  `MAX_CARDS_SEEN`), `seed` 0–4294967295, `mulligans` 0–6, `bottom` ≤ `mulligans` ids (each
  ≤ 200, no comma), `draws` 0–100, `opening` 0–40, `sections` ≤ 200 names (each ≤ 100),
  pricing `page` 1–10000 and the list caps above;
  `get_product_holdings` 1–100 product ids (each ≤ 200); `list_product_holdings` `limit` 1–25
  (default 10), `page` 1–10000, `query` ≤ 200, `set` ≤ 20; `add_products` / `remove_products`
  1–50 items, quantity 1–100 per item, product ids ≤ 200 (the card adjust's caps, through its
  own `check_item_count` / `item_delta`); `add_deck_to_collection`'s `precon` ≤ 200;
  `list_life_games` `limit` 1–20 (default 10), `page` 1–10000 (exact `total`, `has_more`);
  `get_life_game` 30 history entries a page, `history_page` 1–10000 counted back from the
  newest (exact `history_total`, `history_truncated` = older changes remain) — every life
  write that answers with a game returns the newest page only; `get_deck_records` 50 a page,
  `page` 1–1000 (exact `total`, `has_more`); `start_life_game` at most 12 players; `change_life` 1–20 changes,
  `delta` −1000…1000, `set_to` within the counter's own range; `add_life_player` the core's
  12 seats, `reorder_life_players` 1–12 ids; `list_leagues` 25 a page, `page` 1–8; `get_league`
  `round` 1–100, 100 tables and 100 deck records an answer; `create_league` ≤ 64 `players`;
  `add_league_match` 1–12 `player_ids`; every `handle` ≤ 25 (the one handle cap);
  `get_card` 25 combos (text ≤ 400), 50 products, 25 precons a page (`precons_page` 1–1000),
  120 price points (newest kept — also `get_product_analysis`); `list_sets` `limit` 1–100
  (default 25), `page` 1–1000; `get_set` 10 drops a page, 30 cards per drop;
  `get_product_analysis` `copies` 1–36 (the core's 36 packs / 1200 cards), 10 top cards, 50
  containers; `list_holdings` `limit` 1–100 (default 25), `page` 1–10000, `query` ≤ 1000;
  `get_holdings_analysis` `sets` / `product_sets` 50 a page, `set_drops` / `set_subtypes` 10
  groups a page with 30 printings a group (`held_cards` exact; `page` 1–1000), `bulk_max_cents`
  0–1000000 (REST's `MAX_BULK_THRESHOLD_CENTS`, refused rather than clamped), 60 history points
  (newest kept), 10 top holdings, 5 movers a list; exports `limit` 1–500 rows (default 200), `page` 1–10000;
  `import_collection` / `import_deck` `url` ≤ 500, `provider` ≤ 50, the 20-entry
  `unmatched_sample`; `compare_decks` 200 deck-wide lines + 200 section entries (+ 200
  `missing` names per snapshot side); the snapshot tools the REST caps (25 manual / 5 `auto` / 5
  `assistant` per deck, a 100-character label);
  `get_needed_cards` `limit` 1–100 (default 50), 10 deck names per card; `get_shared_cards`
  `deck_ids` 1–200 (the core's `MAX_SHARED_DECK_IDS`), `limit` 1–100 (default 50), `page`
  1–10000, 10 deck names per card (`deck_count` exact); `get_buildable_precons` `limit` 1–25
  (default 10), `page` 1–1000, `query` ≤ 200, `set` ≤ 20, `type` ≤ 100; a `precon` slug ≤ 200;
  `get_buy_list`
  `limit` 1–200 (default 100), `page` 1–100, over REST's 500-row list; `find_decks_with_card`
  100 decks; `get_sharing` 100 public decks; `get_public_profile` 25 decks;
  `list_price_alerts` `limit` 1–100 (default 25), `page` 1–1000; a 256 KiB request body (which
  also bounds pasted import content).
- **Stateless JSON only.** `with_legacy_session_mode(false)` + `with_json_response(true)`:
  no `Mcp-Session-Id`, one `application/json` body per request (the production origin sits
  behind Cloudflare — no long-lived streams), notifications `202`, GET/DELETE `405`. Both
  protocol eras are served (legacy `initialize` 2024-11-05…2025-11-25, stateless
  2026-07-28 with per-request `_meta` + `server/discover`) — don't narrow
  `supported_protocol_versions`. The capabilities are `tools`, `prompts` and `resources`, the
  last two **bare** (`server.rs` `get_info`: no `listChanged`, no `subscribe` — there is no
  stream to notify on); `security_tests::mcp_prompts_resources::both_eras_advertise_prompts_and_resources_bare`
  pins it. A prompt or resource handler takes the same request principal as a tool call
  (`principal_of` / `require_principal`).
- **Prompts are static text that never weakens a rule.** `mcp/prompts/` holds six
  (`upgrade_precon`, `tune_mana_base`, `review_deck`, `budget_deck`, `finish_deck`,
  `game_night`; the registry in `mod.rs`, the text in `workflows.rs`); `prompts/get` reads no
  user data and no database. Pinned in `mcp/prompts/tests.rs`: every prompt carries
  `CONFIRM_EACH_CHANGE` (which also says to call a tool that takes `preview: true` that way
  first and show what it returns); `LIFE_CARVE_OUT` appears exactly where `change_life` /
  `undo_life_change` are named and names only those two; every prompt naming a deck card write
  carries `SNAPSHOT_FIRST`; one that asks for the `bracket` or `combos` analysis keeps its
  caveat (`BRACKET_CAVEAT`, `COMBOS_CAVEAT`); and every backticked tool name is in
  `server::tool_list()` — a renamed or removed tool fails `cargo test`, so update the prompt with
  it. Arguments are **data**: `sanitize_argument` (every Unicode whitespace character but a
  plain space → a space, so U+2028/U+2029/U+0085 cannot open a line; other control characters
  and bidi controls dropped — `text::is_stripped_from_display`, the OAuth client-name
  predicate; the Unicode tag block U+E0000–U+E007F dropped, prompt-only; trimmed), capped at `MAX_ARGUMENT_CHARS` (200, after
  sanitising), rendered only as a quoted JSON string literal (`Args::quoted`). An unknown
  prompt, an argument the prompt does not take, a non-string value, an over-long one or a
  missing required one is `-32602` — never a panic, never silently dropped.
- **Resources are the caller's own decks, read through the tool's core.** `mcp/resources.rs`:
  `tcglense://deck/{deck_id}` (`DECK_URI_TEMPLATE`, the only template —
  `resources/templates/list` lists nothing else); `resources/read` calls the `get_deck` tool's
  core (`tools::decks::get` — `load_deck` first) and serialises its own output type as one
  `application/json` text item, so the resource and the tool are one shape
  (`security_tests::mcp_prompts_resources::resources_are_the_callers_decks_read_exactly_as_get_deck`
  asserts equality with the tool's `structuredContent`); `resources/list` is `list_decks`' core,
  its first page only (`MAX_DECKS_LISTED`, 100, most recently updated first, no cursor) —
  never the catalog. Only the canonical URI parses (`parse_deck_uri`); a foreign, unknown or
  malformed deck and any other URI are **one** `"resource not found"`
  (`ErrorData::resource_not_found`, `-32002`; rmcp answers a 2026-07-28 peer `-32602`) with
  nothing to tell them apart (`a_foreign_unknown_or_malformed_uri_is_one_resource_not_found`).
  The one other refusal is the deck seal's (a deck in play against the caller's assistant —
  `-32600` with the seal's message, never "not found"; the list shows such a deck as in play,
  with no card count — § the play tools below).
  Read scope suffices and nothing writes; they ride the HTTP-layer limiters and charge no
  Analytics/Import class; results carry `cacheScope: private`, `ttlMs: 0` (2026-07-28 era).
  Card, precon and set reads stay tools — a new template or a non-deck resource is a new
  surface (and possibly a consent change), not a convenience.
- **Host and Origin validation stay on**, derived from `PUBLIC_SITE_URL` at router build
  (`mcp::allowed_hosts` / `allowed_origins`: the public host + loopback; the public origin +
  any loopback origin; an absent `Origin` passes, a present untrusted one is `403`). So the
  reverse proxy must forward the public `Host`, and `PUBLIC_SITE_URL` must be the host
  clients use (the API & apps page shows that URL from `GET /api/config`'s `mcp_url`, never one
  composed from the page's origin). There is **no CORS** for `/api/mcp` or the OAuth
  client endpoints (discovery, register, token, revoke) beyond the app-wide Vite dev-origin
  allowance (`router::cors_layer`, which admits `http://localhost:5173` on every route in
  every build): `CORS_ALLOWED_ORIGINS` never applies to them (`router::open_to_app_origins` —
  a new endpoint for third-party clients goes on its closed list; pinned by
  `security_tests::cors`), and `mcp::allowed_origins` doesn't read it either. So
  browser-based clients calling them from a page on any real origin are unsupported — the
  loopback `Origin` allowance is for local tools, not browsers; don't describe it as
  browser support (the MCP Inspector works in CLI mode or through its local proxy).
- **Both limiters apply, per-IP first.** Layering (outermost → innermost) is `no_store` →
  per-IP → per-user → MCP auth → `rmcp` — the per-IP backstop **outside** the per-user
  limiter, unlike `private` (whose per-IP classes are the unauthenticated auth endpoints),
  so a request over the per-IP quota is refused before the per-user limiter spends a
  credential lookup on it (`security_tests::mcp::the_per_ip_backstop_runs_before_the_per_user_limiter`).
  All are `route_layer`s (a plain `layer` also wraps the group's fallback, and the MCP auth
  would then answer every unmatched path in the app with its 401). The limits: the per-user
  General bucket (300/min, shared with the user's session, keys and REST tokens) and
  `IpRoute::Mcp` (600/min per IP, a deliberately generous unauthenticated-flood backstop —
  hosted assistants share egress); the tools above that do an Analytics or Import route's work
  (`get_needed_cards` only with a `precon`) also charge that stricter class in the tool.
- **An unmatched path is the router's own 404, whatever is enabled.** `Router::merge` keeps
  the fallback of the router merged **last**, so `build_router` merges an empty
  `unmatched` group (per-IP limited, `no-store`) after every flag-gated group; without it
  turning MCP (route layers only) or the mirror on would change every unknown path's 404
  (`security_tests::mcp::unmatched_paths_stay_404_with_mcp_on`). Keep it last; the SPA document
  fallback (`WEB_ROOT` or `WEB_SHELL_URL`, § SPA documents, SEO and sitemaps) replaces it.

## Collection and wish list

- Collection and wish list are **independent tables** that share the ts-rs DTOs in
  `handlers/shared/holdings.rs` — editing a shared card shape changes both wire surfaces.
  Card holdings use **external** card ids; both counts zero deletes the row. A filter on
  *what is held* (the copy-count filter, `min_copies`/`max_copies`/`finish`, issue #677) is a
  `ListParams` field resolved once in `resolve_holdings_list` and applied inside each twin's
  query builder — **never a `q:` leaf**: the search compiler is shared with the public,
  CDN-cached catalog listing and must not learn per-user state (`is:foil` matches the
  catalog's finishes, not the user's; the MCP `list_holdings` takes `finish` / `min_copies` /
  `max_copies` as arguments mapped onto those `ListParams` fields, never into its `query`).
  Landing in the seam is what lets the `.txt` export, the MCP listing and export tools and
  the grouped views inherit it, and the SPA mirrors the one URL grammar for it in
  `lib/holdingsFilter.ts`. **The breakdown** (`GET /api/{collection,wishlist}/{game}/breakdown`,
  issue #680 — value by rarity / colour / type / finish + the top holdings by *held* value) is
  the twins' third analytics read and lives in the seam too: `handlers/shared/breakdown.rs`
  folds a `BreakdownRow` (the `SummaryRow` widened by four facet columns, projected through
  `narrow_breakdown_rows` on top of the summary's own column list) and embeds
  `summarize_holdings` over the same rows, so its `summary` **is** the header's; each twin
  contributes only its entity query. It rides `analytics_cache` like value history and movers,
  but keyed per **surface** (`HoldingsSurface::{Collection,Wishlist}`) — every wish-list card
  write must `bump_surface_holdings(Wishlist, …)`, or the cached wish-list breakdown outlives
  the edit — and the per-user `analytics` bucket. The type bucket reads the type line's *first
  card type* through `shared::type_line::primary_type` (the same supertype table the Archidekt
  CSV export splits on). Both surfaces
  also hold sealed products in independent `collection_product_items` /
  `wishlist_product_items` tables (`/api/{collection,wishlist}/{game}/products*`, external
  TCGplayer ids on the wire, same both-zero-deletes rule) through the lower shared seams:
  `handlers/shared/product_holdings.rs`, `lib/api/product-holdings.ts`, and
  `composables/productHoldingQueries.ts`. Collection import/export
  remain card-only; collection value history, the daily value change (`…/value-change`) and
  movers include both card and sealed-product holdings, and every new collection analytics
  read must both ride `analytics_cache` under the Collection surface **and** be listed in
  `UserRoute::from_path`'s analytics class (and, if the MCP `get_holdings_analysis` exposes it,
  read the cached body through a `*_body` core and charge `rate::HOLDINGS_ANALYSIS`), starting from the shared preamble in
  `collection/analytics_inputs.rs` (the holdings reduction + a kind's newest snapshot date,
  so the three surfaces can never disagree about which capture is "the latest"), and running any
  per-holding anchor seek through `AppState::anchor_seeks` (`collection/anchor_seeks.rs`:
  `AnchorSeeks::fetch` splits the query by held item id, runs a few ranges at once under the one
  process-wide limit of half the DB pool, and starts each `AnchorRead` at a different range) —
  never straight on `state.db`, which is serial on a cold cache and outside that limit; its fold
  must not depend on row order across items — except "What
  can I build" (below): its three reads start from `decks::collection_supply` (the needed
  list's supply, not a holdings total), and only its ranking is cached — the detail and buy list
  are bounded one-precon reads computed per request — the SPA
  invalidates its query key alongside
  `collection-value-history`/`collection-movers` in **both** `holdingQueries.ts` and
  `productHoldingQueries.ts` (a sealed write moves the same totals). **Public sharing exposes sealed products too:** the read-only
  `/api/u/{handle}/{game}/products{,/summary,/sets}` reads mirror the authed collection product
  endpoints (`collection::owned_product_{summary,sets}`/`owned_products_page` wrap the same
  `CollectionProductRepository`), gated by the identical per-game visibility flag; the public
  landing (`PublicCollectionView`) renders them through the shared `ProductHoldingSection`
  (public mode = a `handle` prop) and the read-only `PublicProductBrowseView` (a `readonly`
  `ProductGrid`, owner's counts as a static badge).
- **The scanner counts a copy silently only hands-free, on a `fresh` capture**
  (`scan/useScanCapture.ts`; `lib/scan/cardPresence.ts` decides fresh), always as a
  pending `target` delta through the normal commit; any other rescan offers "Add another copy".
  A rescan never overrides a printing the user chose or counts they edited. Hands-free capture
  goes only through `scan/useAutoCapture.ts`: one attempt per `autoReady` rise, blocked while a
  problem needs the user — an **uncertain** match (`match.ts::isUncertain`: under 6 bits ahead
  of the nearest other name, not keyed by the set line) included, until the user picks, edits,
  adds or discards it. A doubtful **automatic** read with a card on screen commits and counts
  nothing (outcome `unsure`), and a doubtful read never adds a copy in any mode; Stop, leave and
  page-hide still save the card on screen. A card
  captured but not taken in is `owed` (`scan/useScanCapture.ts`) until it is taken in or the user
  counts it; it is retried only through the camera's `release()`, never captured again directly,
  and never for a read that wasn't fresh. Pending copies and their finish survive a printing or
  name correction.
- **The scanner writes through one destination seam** (`web/src/composables/scan/`): the
  session (`useScanSession`) owns the rapid-add rhythm — a match is tentative until the next
  scan, Stop, navigation or page-hide commits it, one shared in-flight commit, a failed save
  keeps the match on screen — and asks the active **writer** (`ScanWriter`: `mode` + `commit`
  → a `ScanReceipt`) for the one write; `useScanTargets` builds every writer at setup and picks
  one off the destination key (`lib/scanDestination.ts`: `collection` · `wishlist` ·
  `binder:<id>` · `binder:<id>:gaps` · `deck:<id>`, the `?to=` deep link — built elsewhere only
  through `scanRoute` / `ScanCardsLink`, always explicit (`?to=collection` too) — and the
  remembered `scanPreferences` value, which only a bare `/scan` resumes: any present `?to=`
  wins; anything malformed — or a binder/deck the loaded list lacks — is the collection, the
  session falling back to it whenever that is so and nothing is locked, **without** committing
  to the gone place: the tentative card stays and commits to the collection, with a notice). The twin surfaces
  are **one** writer parametrized by surface (`holdingsWriter.ts`, each surface's own
  `makeHoldingQueries` entry query + set mutation — never a copy of the other's path),
  `absolute` counts (owned + the scanned copy), Undo = the counts from before the write. A
  binder (`binderWriter.ts`) and a deck (`deckWriter.ts`) are `additive` (copies to put in
  now): a binder placement is **position-less** — the server's rule picks each slot (the card's
  reserved gap first, else the lowest free slot), never a client copy — one request per finish
  (so `added_to_collection` is attributable; a refused second finish rolls the first back, and
  what that rollback can't reverse comes back as its own receipt on the error —
  `ScanCommitError.landed` — which the session logs, so Undo reaches it, and counts as written),
  gaps-only mode sends `reserved_only` (a card with no gap waiting is `no_reserved_gap`, kept
  tentative); its Undo re-reads the binder, removes exactly the slots it filled that still hold
  that copy (others left and reported), takes the copies it added back out of the collection
  (the additive adjust) for a finish whose slots all came out, and re-reserves each slot that
  was a gap before the write (explicit position, the gap's own card). A deck add files through
  the deck add box's own section rule (`'auto'` = `automaticDeckSection`, no safe bucket =
  `needs_section`, never a guess) via `useSetDeckCardMutation` (its `invalidateDeck` covers the
  analysis family), each commit and Undo from a fresh read: commit writes now + added, Undo now
  − added (floored). Every log entry keeps its receipt and destination, so it is undone where it
  went even after a destination switch; a switch to another place first commits the tentative
  card to the old one (a failed save leaves the destination unchanged). A server refusal that
  names its reason is `refused` (shown with that reason), only a transport/5xx failure `failed`
  (`scan/types.ts` `scanWriteError`). A linked binder's "add to both" yes resends only the
  refused card and counts — any change to the panel drops the question. The add-by-name box
  follows the destination: the twin surfaces through its own dialog (`list`; its saves reported
  through the `reportSaved` callback with the list written to, logged against that list even
  when it lands after a destination change unmounted the box), a binder/deck through
  `pickOnly` — a picked name starts a tentative match in the review panel, the same
  commit/undo path, the term cleared only once the session accepts it; it never writes to the
  collection while another destination is chosen.
- **"What can I build" is a collection analytics read over the precon catalog** (issue #762,
  `handlers/collection/buildable/`): `GET /api/collection/{game}/buildable/precons` ranks the
  game's precons by how much of each the caller's collection holds; `…/{slug}` and
  `…/{slug}/buy-list` are one precon's missing cards. Its rules, all pinned by
  `security_tests::buildable_precons`:
  * **A separate authed read, never a field on the public precon payload** (§ Preconstructed
    decks) — `AuthUser`, the private no-store group, `UserRoute::from_path`'s Analytics class
    (`buildable/…`), the MCP tools charging `rate::BUILDABLE` / `BUY_LIST`. Only the caller's
    collection is read; `slug` is the precon's wire identity (its id is re-minted each sync).
  * **The needed list's rules, over the deck proper.** A precon's command zone + mainboard
    (`catalog::DECK_PROPER_BOARDS` — what `card_count` and the tile price count; the sideboard
    never) is folded **by identity** (`decks::identity_key`) over any printing, its single-finish
    rows combined, against the **whole** collection (`decks::collection_supply`; the user's own
    decks' demand is not subtracted). Counts are **copies**, owned capped per card
    (`min(held, wanted)`). The missing list **is** the needed fold with the precon as the demand
    (`decks::precon_shortfall_rows` → `group_demand` + `shortfall_rows`, the decks' list's own
    halves — never a forked copy), shaped by the same `needed_cards_from` / `buy_list_from`; the
    ranking row is folded by `fold::build_catalog` + `standing` and a test pins the detail's
    `summary` equal to it and its `totals` equal to the row's missing figures. A change to either
    side's identity, pricing or board rule must move both.
  * **Basic lands are split out, not dropped**: every row reports all-card and non-basic counts,
    and `share` is over the non-basic cards (over every card for a basics-only list). "Basic" is
    the deck analysis's own test (`decks::is_basic_land_type_line`, which `card_copy_limit`'s
    `is_basic_land` delegates to — one implementation) — never a second list of names. It is
    decided **per precon line**, from that precon's own rows (`fold::Line.basic`; a printing
    with no top-level `type_line` reads its first stored face, `CatalogRow::is_basic_land`),
    never per identity across the catalog — otherwise a ranking row would depend on which
    other precons run the card and stop matching its own page's `summary`.
  * **Money**: missing copies at the cheapest printing (the needed list's `cheapest_usd` rule:
    oracle-wide via `load_cheapest_by_oracle`, else the list's own printings); an unpriced
    missing card is counted (`missing_unpriced_cards`), never $0, and the cost is `null` when
    nothing missing is priced. `sort=cost` puts a floor after every known total, and a list
    with no priced missing card (no floor at all — never a $0 one) after every floor.
  * **Caching**: the ranking rides `analytics_cache` (Collection surface; the params and the
    precon catalog's version — `MAX(precon_decks.id)`, which every wholesale rebuild moves — in
    the key), over a per-process memo of the folded catalog side (`buildable::catalog`, in
    `AppState::precon_catalog`) keyed on that version **and** the game's price epoch
    (`AnalyticsCache::price_epoch`) and aged out after the analytics `BODY_TTL` (the backstop
    for a failed or reset epoch bump, as for the cache's bodies); a degraded epoch read bypasses
    the memo, never guesses. A fold reads its slugs in the row query (one snapshot, so a fold
    racing a rebuild never comes back empty) and is not memoised if the version moved while it
    ran. A
    new writer of the precon tables that does not re-insert the `precon_decks` rows (so the max
    id stays put), or of card prices / oracle ids / type lines outside a sync tick, must bump the
    price epoch or the memo and the cached pages outlive it. The detail and buy
    list are bounded (one precon) and computed per request. The SPA must invalidate the ranking
    and detail query keys in **both** `holdingQueries.ts` and `productHoldingQueries.ts`, like
    every collection analytics read.
- **"Missing from a set" is one definition, collection only** (`handlers/collection/missing.rs`,
  no REST route yet — read by the MCP `get_holdings_analysis` kind `set_missing` and the
  `sets` kind's collection rows). A wish list is wants, so nothing is missing from it (the
  tool refuses it, "collection only"). A set's printings are its **grid** rows —
  `catalog::catalog_cards` narrowed by `set_code` (every grid builds from it, so a folded ★
  is not a printing of its own); a held card covers `COALESCE(folded_onto_id, id)`, so a held
  ★ covers its base. The missing printings are valued one copy each at
  `valuation::cheapest_single_cents` (the lower of `price_usd` / `price_usd_foil`; **never
  etched** — etched is a price, not a holding, so an etched-only printing is unpriced); an
  unpriced printing adds nothing and is counted (`unpriced`), never valued at zero; the
  value is `null` when none is priced. The count is the **enumeration** — the rows the value
  sums over — never `card_count − owned_cards` (the provider's stored count includes printings
  the catalog doesn't list, and a held base *and* its held ★ are two owned rows but one grid
  row), so the two can differ slightly; don't clamp one to the other. The fold, sort and page
  run in Rust over two bounded, bound-parameter queries (one set is bounded; sorting by the
  same cents the total sums keeps the order and the figure one number); the `sets` rows read
  two queries for the page's sets together, never one per set and never the analytics cache.
  "What is held" stays out of the search grammar here too — **never a `q:` leaf**.
- **The additive `adjust` is the PUT's twin, not a second write path.**
  `POST /api/{collection,wishlist}/{game}/cards/{id}/adjust` moves a card's counts *by* signed
  deltas through one core, `handlers::shared::holdings_adjust::adjust_card_holding` (the two
  handlers are thin wrappers; an in-process caller calls the core). It keeps every PUT rule —
  external ids via `load_card`, `MAX_CARD_QUANTITY` (over it = `422`, nothing written), both
  zero deletes the row, `updated_at` moves, and the surface's `bump_surface_holdings` on every
  write — and adds two of its own: a removal **saturates at zero** (never a 422), and the write
  is atomic: one transaction whose **first statement is the write** (an `ON CONFLICT DO UPDATE`
  reading the row's own column, or an `UPDATE` for a pure removal), so the row is locked before
  it is read back. Never "read, add in Rust, write" here — that loses concurrent `+1`s on
  Postgres (and fails under SQLite's write lock). Pinned on both backends:
  `security_tests::holdings_adjust::concurrent_adjusts_are_atomic` runs over a file-backed
  SQLite pool of several connections (the in-memory fixture's single connection would
  serialise every transaction; a control test shows the pool catches the forbidden shape),
  and `integration_pg::holdings_adjust_is_atomic_on_pg` in the Postgres CI job. A new side
  effect of the card PUT lands in the core too.
- **A printing change moves copies; it is the adjust's engine twice, in one transaction.**
  `handlers::shared::holdings_move::move_card_holding` (no REST route yet; its caller is the
  MCP `change_card_printings`) moves `n` copies of **one finish** (foil — etched included — or
  regular) from one printing to another of the same card on either surface: the same-card
  check (`shared::lookup::require_same_card`, the deck printing swap's own) and
  "a different printing" run before any write; then one transaction whose **first statements
  are writes on both rows, the lower card id first** (`UPDATE … SET updated_at` each, the
  `touch_deck` pattern — so the rows are locked before a count is read; never
  read-then-write — and in one fixed order, so opposite moves A→B / B→A serialize rather than
  deadlock on Postgres, pinned by `integration_pg::holdings_move_serializes_opposite_moves_on_pg`;
  the not-held `404` reads the source touch's `rows_affected`, and a failed move rolls the
  target's `updated_at` bump back with the rest), then
  `holdings_adjust::apply_delta_in` — the adjust's statements on the caller's transaction —
  `-n` on the source and `+n` on the target, so exactly the copies removed are added, both
  zero still deletes the source row, and a target over `MAX_CARD_QUANTITY` rolls the source
  back. Unlike the adjust it **refuses rather than saturates**: no copies of that finish is a
  `404`, more than held a `422`, nothing written. Its side effect is the adjust's
  (`bump_surface_holdings` for the surface — the wish list's too). `apply_delta` is now the
  thin begin/commit wrapper over `apply_delta_in`; a new composed holdings write reuses
  `apply_delta_in` inside its own transaction rather than opening one per delta.
- **Every multi-row `collection_items` writer locks in ascending card id.** A transaction that
  writes more than one holding row takes its row locks lowest `card_id` first, so any two of
  them queue instead of deadlocking on Postgres (40P01; SQLite's single writer serialises them
  anyway): the printing move (lower id first, above), the binder placement
  (`binders::allocation::lock_collection_rows`, then its `apply_delta_in` adds sorted the
  same way) and the import's `collection_import::reconcile::apply_plan` (its plan is built
  from `HashMap`s, so it sorts — upserts and Replace-mode deletes interleaved in one ascending
  pass, one statement per row, never a multi-row `IN (…)` delete whose lock order the planner
  picks). A new multi-row holdings writer sorts the same way.
- **The sealed-product `adjust` is the product twin of the card one, on the same engine.**
  `handlers::shared::adjust_product_holding` (`shared/product_holdings_adjust.rs`) moves one
  product's counts by a signed delta on either surface — one core dispatched by
  `HoldingsSurface`, with no REST route over it yet (its caller is the MCP `add_products` /
  `remove_products`). It does not re-implement the write: the two product holding entities
  implement `CardHoldingTable` (their `product_id` is the engine's key column), so
  `holdings_adjust::apply_delta`'s write-first transaction, saturation at zero, rollback over
  `MAX_CARD_QUANTITY` and both-zero delete are the card adjust's very statement, and
  `HoldingDelta::validate` gives both adjusts the same `422`s. The product resolves through
  the `PUT`'s own `load_product` (unknown = `404`). **Side effects have one seam:**
  `shared::product_holdings::after_product_write`, which the absolute `PUT`
  (`set_product_holding`, via `ProductHoldingRepository::SURFACE`) and the adjust (only when
  it wrote) both call — the Collection surface bumps `analytics_cache`
  (`bump_surface_holdings(Collection, …)`, since collection value history, value change and
  movers include sealed products), and a **wish-list product write bumps nothing**, as the
  wish-list product `PUT` never has: the wish list's only cached analytics read, the
  breakdown, covers cards only. A new side effect of a product write lands in
  `after_product_write`; a sealed-product read added to the wish-list breakdown (or any other
  wish-list analytics) must make its wish-list arm bump.

## Sealed products and booster odds

- **No number on a sealed product's page is a count of a copy's physical cards** — with two
  exceptions, a per-pack *expectation* and one seeded *simulation*, both qualified on the wire
  (the booster bullet below). Nothing the card sections carry is such a datum, so none of them
  may be worded as containment. Of the
  card-section keys only `contains` is a guarantee; `exclusive` is a **subset** of the
  `booster` pull pool (never added to it) and `variable` is a randomized configuration, so a
  total summed across sections is a *pool* size —
  a booster with a 600-card pool holds ~15 of them, which is what "Cards in this product (600)"
  used to claim. `sealed_contents` also has **no quantity column**, so a section total counts
  **distinct cards** (a precon's 30 Forests are one row); only `ProductComponent.quantity` counts
  pieces, which is why "N items in the box" sums quantities rather than line items.
  The rule binds the MCP `get_product` tool as much as the page — it reads the same cores
  (`product_components`, `product_card_section_list`, `product_cards_page`), names a section's
  count `distinct_cards` and carries a static `note` with the certainty split (§ MCP server) —
  and `get_card`'s `products` section (only `membership: "contains"` guaranteed) and
  `get_product_analysis` (the EV's per-pack figures renamed so none reads as a copy's card
  count, `/open` worded as one simulated opening, `/ev`'s `null` an `available: false`, never
  an error), while `list_product_holdings` / `add_products` count sealed copies, never cards.
  `web/src/lib/productCounts.ts` is the single seam that folds a manifest into per-certainty
  counts and words the heading + the overview chips from them (shared so the two can't disagree);
  it **mirrors** `CardSection::classify`'s key set, display order, and unknown-key→`variable`
  fallback, like `lib/legality.ts` mirrors the format table — a fifth key or a reordering lands on
  both sides. A label that names a pool must be true of the block it heads: the `booster` section
  is the pool's *shared remainder* whenever `exclusive` was split out above it — and its blurb
  describes what *these* boosters open, never "what the other boosters have" (the remainder spans
  special printings the main boosters don't carry, so that reading was wrong). The exclusive
  split itself is judged **only for a product whose own `product_type` is a booster family**: a
  bundle never gets an `exclusive` section, however premium the booster it wraps — its pool rows
  can be direct (nameless `sealed` refs attribute nothing), which made the old contained-family
  split surface "Exclusive to Collector Boosters" on bundle pages the inherited-hiding can't
  touch (issue #646 follow-up). **Exclusivity is a stored column, never re-derived in a read**
  (`sealed_contents.exclusive`, `m..085`): it is a cross-product fact — decided by every
  sibling booster's whole pull pool — so judging it per request scanned that pool on every page
  turn (7.2s over 7,968 rows in production), and it is a *sort* key too, so no page could narrow
  it. `catalog::sealed_exclusives` stamps it **per sync tick, and at boot only on the no-sync
  path** — wired exactly like `precon_values` rather than into the ETag-gated derivation,
  because the judgement also reads
  `products.product_type` — TCGCSV's, which moves on its own sweep — so a rebuild-time fold
  would go stale on a reclassification (and needing no `DERIVATION_VERSION` bump is the other
  half of that choice). The rebuild writes the `false` default; the pass owns the column, and
  a fixture that asserts *either* side of the split must run the pass or it passes vacuously.
  The read still intersects the flag with the plain view's **collapsed** membership — a card a
  product both guarantees and can pull is `contains`, and must not lead the booster pool.
  **Sections split by source, and the split starts at ingest:** the MTGJSON walk stamps every
  membership row inherited through a nested `sealed` reference with the top-level component's
  name (`sealed_contents.component`, same string as the `sealed_components` row, `NULL` for a
  product's own cards). The manifest then renders an **unlisted** sub-product (a bundle's land
  pack — no catalog listing to click through to) as its own named per-certainty sections
  (`component` on the wire, paged via `?component=`), and flags a plain section `inherited`
  when every card came through a **listed** sub-product. The SPA hides inherited
  `booster`/`exclusive` sections — that pool lives on the linked child's page, one click away
  in "What's in the box" — through `visibleProductSections` in `lib/productCounts.ts`, shared
  by ProductCards and ProductOverview so the chips can never count a pool the sections hid.
  An inherited `contains` stays visible (hiding a guarantee loses information); the flat
  (`?section`-less) `/cards` list stays whole-product and per-card-deduped for API consumers.
  **The two exceptions are an expectation and a simulation, and they ride the same seam.**
  Since #682 the API does hold each booster's own sheet configuration, so
  `PackEv.cards_per_pack` — the cards an
  **average** pack deals — and the expected values beside it are genuine per-pack numbers, the
  only ones on the page, and a `PackOpening`'s totals are one seeded roll of the dice. Neither
  may be worded as contents or as a promise, and `productCounts.ts` words both:
  `expectedValueHeading` ("per pack" vs "per copy", always "on average"), `cardsPerPackLabel`
  (a fractional expectation printed as the range it really is — `14–15 cards per pack` — never
  a fake decimal), `oddsLabel` ("1 in 24 packs"; "most packs" under 1.5, where a ratio stops
  informing), `boosterLabel`, `evVersusPrice` / `openingVersusPrice` (a *share of* today's
  price, never a gain), `openingSummary` (past tense, singular to this run). Its spec pins that
  no such string reads as containment and that every money figure keeps its qualifier, and each
  response's server-authored `caveats` are meant to be **shown**.
  **Saving an opening as a deck** (`POST /api/decks/{game}/from-opening`, MCP `create_deck`'s
  `from_opening`, issue #763) is the simulation exception carried into a deck: it replays the
  `/open` core with the caller's seed (required — a seedless save would store a roll nobody
  saw) through `product_opening_pool`, the same loader, bounds and second-pass row filter, so
  the `Pool` section is the opening shown, card for card; card ids only (booster row ids never
  reach the wire). The response keeps the run's `caveats` beside a fixed `note` (`POOL_NOTE`),
  and the stored description, the SPA's "Save as deck" copy and the tool text all say it is
  one simulated opening, not a real copy and not cards the user owns.
- **A token is contents only when its printing is a Secret Lair token (`setCode` `SLD`).** A
  `deck` reference contributes its main board + commander plus the Secret Lair token printings
  on its `tokens` board, **whatever the deck's type** — a drop's token (SLD #1613, the Wolf in
  "Featuring: Not a Wolf") and a Secret Lair Commander deck's numbered tokens ("Everyone's
  Invited!"'s Shapeshifters SLD 1906–1909) alike, each at the finish the entry states
  (`isFoil`). A direct `contents.card` reference resolves a Secret Lair token by **uuid** too
  (the Garfield Lasagna Food token promo, SLD #918), as `variable` inside a `variable` config.
  Every other token — an ordinary precon's, a bundle's AFR/CLB dungeon or Initiative card, a
  prerelease kit's Wolf, the generic `VOW`/`STX`/`MKC`/`PLST` tokens on "Odds and Ends" and
  Hatsune Miku — stays out, pinned by `non_secret_lair_deck_tokens_are_excluded` and
  `direct_card_refs_resolve_only_secret_lair_tokens`. The gate **is** the bridge:
  `Indexes::sl_token_uuid_to_scryfall` holds only token printings whose own `setCode` is
  `sld::SET_CODE`, uuid-only, consulted after the card bridge (a card always wins) by the
  `tokens` board and `card_ref`'s uuid leg alone — the `(set, number)` leg, booster sheets and
  the precon builder (`scryfall_by_uuid`) stay card-only. Changing which tokens count is a
  derivation change (`DERIVATION_VERSION`'s `contents-N`).
- **Booster odds** — a sealed product's expected value (`GET .../products/{id}/ev`) and its
  seeded pack opener (`.../open?seed&copies`), issue #682 — are three catalog tables plus two
  pure engines (`handlers/catalog/boosters/{ev,open}.rs`). The tables are **rebuilt wholesale**
  by the MTGJSON sealed sync in `sealed_contents`' own transaction — `booster_configs` (a
  booster's pack variants), `booster_sheets` (each slot's weighted pool) and `sealed_packs`
  (which boosters one copy of a product opens, and how many) — so a row id is not stable and
  never reaches the wire, and a change to how the walk flattens a quantity, keeps a variant or
  weights a sheet needs a `DERIVATION_VERSION` bump like a precon slug does (the sync is
  otherwise ETag-gated, so a pure code change takes effect no other way). Nine couplings.
  `booster_sheets.total_weight` counts **every** parsed card, *including* the ones our catalog
  couldn't resolve — that gap is the read's `priced_share` and a caveat, never re-normalised
  away, because re-normalising over what survived would silently inflate every remaining card's
  odds. A **`fixed`** sheet's slot takes its first `count` cards **in stored order**, so
  `booster_sheets.cards` is upstream's order and nothing may sort it. `sealed_packs.quantity` is
  flattened at ingest (a box's `sealed` reference × its `count`, a case of boxes on top of that;
  two sibling references to one pack **sum**, while two `sealedProduct` entries sharing a
  TCGplayer id take the **max** — summing them would sell a 36-pack box as 72 — and the walk's
  path stack, seeded with the product's own `uuid`, guards a self-reference). A configuration
  with no variants, or zero total weight, **opens empty** rather than failing: that is a bug
  upstream, not a bad request, and a public catalog read must not `500` on it. The opener and
  the deck goldfish share **one** generator (`handlers/shared/rng.rs`) and its stream **is a
  wire contract** — the reference-stream test pins SplitMix64's constants, since every shared
  hand and every shared opening depends on them; so is the opener's own derivation (state per
  `(seed, pack ordinal)`, warmed once), which is what makes pack *n* the same pack whatever
  `copies` was. A **seedless** `/open` must stay `no-store` (a random roll is not a function of
  its URL, and the route sits in the CDN-cached catalog group), while a seeded one is ordinary
  cacheable catalog. The bounds — **36 packs** and **1200 cards**, the latter measured off each
  pack's fattest variant — are checked **before** anything is drawn and answer `422`, because a
  `quantity` and a slot count are both ingested data. A **foil** sheet prices at the card's foil
  price and **never** falls back to the regular one (that is a different card's price). And
  `/ev` is CDN-cacheable and answers `{ data: null }`, **not** `404`, for a product with no
  booster data — a commander deck, a randomised `variable` pack, anything MTGJSON doesn't
  describe: nothing to say is not a failure, and an error on every such product is worse than a
  hidden panel.

## Decks

- **Decks** (`/api/decks/{game}*`, issue #363) are a **container** surface — many per user,
  in `decks`/`deck_sections`/`deck_cards`/`deck_folders` — **not** a collection/wishlist twin,
  so they don't ride `makeHoldingApi`/`makeHoldingQueries`; they live beside it and only reuse
  the *lower* seams (`deck_card::Model` impls `HoldingCounts`; the `Card` DTO). A `deck_card`
  has **no `user_id`** (it hangs off `deck_id`), so every deck route must `load_deck` to prove
  ownership first — a deck that isn't the caller's is **404, not 403** (every MCP deck tool
  too: the same `load_deck`, answered as `"deck not found"` — § MCP server). Per-deck sharing is an
  `is_public` **column** on the deck row (not a `collection_visibility`-style table — a deck is
  1:1 with the shareable unit), public at `/api/u/{handle}/decks/{id}` (username-first `409`,
  reusing #361's `resolve_public_user`). A **maybeboard** is likewise a column
  (`deck_sections.is_maybeboard`, issue #570), never a name match: its cards are still stored,
  returned, and edited normally, but every "what is this deck" reader skips them — `summary`
  (vs its sibling `maybeboard_summary`), the list's `card_count`, `needed`, and, client-side,
  legality + analytics. A new such reader must split on the flag too, or the deck page's header
  and the deck list will disagree. The **name** (`is_maybeboard_section_name`) only *seeds* the
  flag where a section is born from untyped text — deck import, and migration 62's backfill of
  pre-flag decks — so a renamed maybeboard stays out and a section merely called "Considering"
  stays in. The deck **list header** carries two *derived* facets beside `card_count` —
  `color_identity` and `commanders` (`handlers/decks/facets.rs`) — and **a deck's colours are
  its command zone's when it has one, the union over its deck proper otherwise**: a Commander
  deck is Mardu because its commander is, not because the 99 happen to play black yet. It must
  keep borrowing *both* of the analysis module's answers, never re-deciding either: which
  sections are the zone is `rules::deck_zone`'s (like the goldfish library's), and whether that
  zone **leads** the deck is `rules::format_leads_with_command_zone`'s — every deck is seeded
  with a `Commander` section, so in a format without a command zone the cards in it are just
  part of the 60, as `evaluate_deck_rules` already treats them. Sideboards are outside the
  union too (`card_count` counts them; colours don't), and `commanders` is capped + name-deduped
  because neither list endpoint paginates. Every `DeckResponse` producer (authed list, public
  list, import, rename, folder move) builds through the one `deck_headers`/`deck_header` seam —
  a third derived field belongs there, not at a call site.
  **The deck pages' analysis stack sits behind one collapsible** (`components/decks/DeckOverview.vue`,
  on the owner, public and precon pages): collapsed by default to a chip strip whose every chip is a
  pure function (`lib/deckOverview.ts`) of the response the matching panel renders — never a second
  read, never a second rule — so the strip can't disagree with the stack it hides; its toggle is
  **persisted** (`stores/deckView`'s `overviewExpanded`) while each panel's own "Details" stays
  per-mount, on purpose (`docs/tradeoffs.md` §Decks). A tenth panel goes inside the slot (with a glance in
  that lib if it has a verdict to state before being asked), or stands outside like the add-cards
  box because it belongs to the list; a control that lives inside must be reset on the overview's
  `collapse` event (the role filter is), and URL-addressed state inside it must open the overview
  (the owner view does for `?compare=`).
  **Deck analysis is server-side** (issue #596): composition + draw odds
  (`/stats`), the legality verdict (`/legality`), the estimated Commander bracket
  (`/bracket`), the tokens the deck makes (`/tokens`), the mana base (`/mana`, issue #670),
  and a seeded sample hand
  (`/goldfish`) all live in `handlers/decks/analysis/`, so a CLI gets what the deck page shows; each is
  mirrored under `/api/u/{handle}/decks/{id}/…` **through the same `analyse_*` core**, so a
  shared deck and its owner's copy can never disagree. All six are **`GET`s taking
  `AuthUser`** — they write nothing, so a read-only key must be able to call them.
  **The mana base is a citation, not a model** (`analysis::mana`): the sources-needed numbers
  are Frank Karsten's 2022 summary table held as a data constant with its source (a test pins
  every number), applied with his **one** stated rule of thumb (gold cards +1) plus three
  simplifications that are this module's own and are named as such in every response's
  caveats — hybrid/Phyrexian/twobrid pips reported but never counted against a colour (which
  is *narrower* than Karsten, who asks for the table number in *combined* sources across a
  hybrid's colours; that union requirement is not computed), a cost past its pip group's last
  row judged as that row (an over-estimate, flagged `clamped`), and an X-cost spell listed but
  never decisive (his advice for one is "the lands you expect to tap", a fact only the player
  has) — and nothing else, never re-simulated. Demand is the library **plus** the command zone
  and supply the library alone (a commander's pips count; its section is never a source);
  which sections are the zone is `rules::deck_zone`'s answer and whether it leads the format
  is `rules::format_leads_with_command_zone`'s, the pair the facets borrow — in a format with
  no command zone the seeded `Commander` section supplies mana like the rest of the 60. Two
  couplings: `cards.produced_mana` stores "produces nothing" as `""` (`scryfall::map`,
  backfilled by `m..079` without touching `updated_at`) so a NULL can mean "not checked yet" —
  the `token_parts` stance — and the `produces:` search leaf's colourless branch reads both
  spellings; and `CardFacts::mana_cost` falls back to the first face's cost, read off the
  front half of a split card only.
  **Tokens are a provider fact, not a grammar** (`analysis::tokens`): what a card makes is
  read off `cards.token_parts` — Scryfall's `all_parts`, filtered at ingest to `token`
  components plus emblems (which upstream files as `combo_piece`, told apart by the printed
  type line) — the same stance legality takes on the legality object. Four couplings.
  The relation is **oracle-level** (every printing carries it), so no union across printings
  is needed; the referenced **id is set-specific**, so tokens group by the *token printing's*
  own `oracle_id` and never by name — Wurmcoil Engine's two Wurms share a name and a type
  line, and merging them would tell a player to bring one. An **unresolvable reference is
  placed in a second pass**, joining a resolved group only when exactly one shares its name
  and type, so deck order can't split one token into two and an ambiguous case is never
  guessed. And **NULL is not `[]`**: `token_parts` is NULL on any row not rewritten since the
  column arrived, so `map::token_parts` writes `[]` for a card that makes none and the read
  reports the NULLs as `unchecked_count` rather than answering "this deck makes no tokens".
  Nothing may state **how many** of a token to bring: "create a Treasure" and "create X
  Treasures" are the same relation upstream, so the response counts *cards*, and the SPA
  panel's tests pin that it never words a token quantity. It counts **cards**, so the sources
  fold by name (`fold_sources_by_name`) like `analysis::fold_by_name` does — a deck row addresses a
  printing, and a split playset is one card making one token, not two.
  **Legality is two modules, not one:** `analysis::legality` judges each card against the
  format's Scryfall data, `analysis::rules` judges the deck (size, copy limit, command zone,
  colour identity) and the former composes the latter, so a new check belongs in the rules
  module, not a third one. Its zone split reads the section **name** (`Commander`,
  `Sideboard`, …) because a `deck_card` has no board role; keep those spellings in step with
  `deck_import::parser`'s. A rule that matches a **card name** goes through `rules::answers_to`,
  never `facts.name` directly: the catalog stores the *printing*'s name, and a Secret Lair
  reversible printing repeats one card either side of a `//` ("Okaun, Eye of Chaos // Okaun, Eye
  of Chaos") — a spelling no other card's oracle text ever uses, which is how a published,
  legal precon came to be told its two "Partner with" commanders couldn't lead together.
  **The copy limit counts a card by identity, not by printed name** (`rules::CardFold`, keyed
  on `needed::identity_key` — the oracle id, else the name): that reversible printing shares
  its card's oracle id (issue #769), so one "Sol Ring" beside one "Sol Ring // Sol Ring" is two
  Sol Rings in a singleton deck, and 3 + 2 across the spellings is five of a 4-of — a
  name-keyed fold saw two cards of one copy each and passed both. The issue is named by the
  card's plain name when the fold holds both spellings (`rules::plainer_name` — only ever a
  swap to one of the `//` name's own halves, so a split card or an MDFC keeps its `A // B`),
  lists every printing involved, and keeps the deck's order; the per-card limit ("any number
  of cards named", "up to seven", a basic land) is read off that representative, whose text
  and type line `CardFacts::from` already take off the first face. `legality`'s restricted
  count and its one-issue-per-card fold use the same key and the same name, so the
  per-card and deck-wide halves name one card one way.
  **A commander is not only a creature** — rule 903.3 takes "a creature card, a Vehicle card, or
  a Spacecraft card with one or more power/toughness boxes", so `can_lead` reads that box off the
  row (`CardFacts::has_power_toughness_box`) and not the station reminder text that explains it.
  It is what separates the seven legendary Spacecraft that lead a deck from The Eternity
  Elevator, which never becomes a creature — a distinction "any legendary Spacecraft" would lose.
  Every deck-wide rule is skipped rather than guessed when the format
  has no profile or the command zone is empty, and "not finished yet" is a `warning` severity —
  a half-built deck must never be reported as illegal. The rules module's one submodule,
  `rules::rulebreaker`, reads the commanders that **rewrite** those rules for their own deck
  (MBC's **Rulebreaker** keyword: Whtz lifts the maximum deck size, the other seven widen
  colour identity for the cards they name). It is a **grammar over the card's own text**, not
  a list of ids — the same principle as `card_copy_limit` reading "any number of cards named"
  — gated on the `Rulebreaker` keyword line, which every phrase it keys on is exclusive to.
  Four couplings. The effects are read off the **command zone only** ("a deck with *this*
  commander"), so the same card in the 99 — or in a format with no command zone, where every
  deck still carries a seeded `Commander` section — grants nothing; tests pin both halves,
  because reading them off the whole deck instead leaves every other test in the module green.
  A Rulebreaker the grammar **can't** parse stands the widened rules down rather than
  reporting a deck illegal against rules the card may have lifted — and a descriptor list is
  therefore read **whole or not at all**: stopping mid-list would keep the descriptors already
  read *and* drop the rest, which is both too generous and, on the half it drops, a false "in
  breach". Tolabow's "one colour of your choice" is spent on the colours that save the most
  cards, because the player chooses after building; the search is bounded by the five colours
  and resolves each named card's needs once, so neither the deck nor its copy counts enters
  the exponent. Finally, effects are **deduplicated and collected per distinct card**, never
  per deck row: every effect is later tested against every card name, and a deck's
  command-zone row count is caller-controlled (section names are unique only
  case-sensitively, so all 200 sections can read as `Commander`) — holding one copy per row
  made a public `…/legality` read 137x slower on a deck built to do it. The format table + the breach-severity
  order are **mirrored** in `web/src/lib/legality.ts` (a dropdown must not wait on a request)
  with tests pinning both sides, like `lifeLayout.ts`; `GET /api/games/{game}/formats`
  publishes the server's copy. The default library the odds and the goldfish shuffle is derived
  from `rules::deck_zone`, **never a second list of names** — a section the stats called
  non-library while the rules called it the command zone would deal an Oathbreaker deck its own
  oathbreaker. The **goldfish is stateless**: the hand is a pure function of
  `(seed, mulligans, what was bottomed, how many drawn)`, all in the query string, so there is
  no session table and a hand is reproducible from a URL — which is why its shuffle is a
  hand-rolled SplitMix64 + Fisher–Yates rather than `rand`, whose generators don't promise a
  stable stream across versions. Two consequences of that statelessness are load-bearing:
  the seedless public mirror answers **`no-store`** (a random seed makes the response not a
  function of its URL, so a CDN would pin one visitor's roll for everyone), and the shuffle
  is **bounded** — it materialises one slot per *copy* and a deck row's counts are
  caller-controlled, so an oversized library is a `422`, never an allocation. For the same
  reason the command-zone check counts copies instead of expanding them; **nothing on these
  paths may go per-copy.**
  **Group draw odds are exact and bounded** (`analysis/odds/`, issue #763): `/odds` answers
  P(every condition holds) for up to **4** AND-combined conditions, each "at least `min` (at
  most `max`) of a group" — card names (matched through `rules::own_names` — the full name
  or either `//` half, never `facts.name` alone, so "Fire" counts "Fire // Ice", an MDFC
  answers to its front face and a reversible `Name // Name` printing to its card; a row is
  in a group once however many of its names the group lists, which keeps the classes
  disjoint, and `unmatched_names` reads the same names), `lands` (the composition's own
  `type_words` land test), a `DeckRole` (the roles read's own `matches_role`, never a second
  grammar) or a section by name. One concern per file: `params.rs` is the query grammar
  (`<min>[-<max>]:<group>` joined by `;`, names escaped with `\`) and **every bound**
  (`MAX_ODDS_CONDITIONS` 4, `MAX_GROUP_NAMES` 20, `MAX_CONDITION_COUNT` 8, `cards_seen` 1–30 —
  each a `422` before any deck loads; the MCP tool runs the same `validate_conditions` before
  its charge and the core re-validates); `dp.rs` is the pure maths — the library partitioned
  into disjoint classes by membership bitmask (overlapping groups), then a
  multivariate-hypergeometric DP whose state is each condition's count **capped at its
  threshold** (`min`, or `max + 1` so "exceeded" stays distinguishable), with scaled weights
  so no binomial overflows, pinned against **brute-force enumeration**; nothing per-copy.
  Raising a bound grows the state as the product of the caps — the worst case (four bounded
  conditions, every overlap present) is ~10⁴ states, tens of milliseconds; re-measure before
  raising one. The library is the stats read's (`default_library_section_ids` / `sections`),
  and the answer says whether the command zone is in it (`command_zone_copies`, the first
  caveat): out by default, in only when the `sections` override names it. **A role group is a floor**: the grammar declines when unsure, so the true odds can
  only be higher — `is_floor` + a caveat on the wire (as the bracket carries its floor), and a
  role group takes **no `max`** (an upper bound would make the floor claim false; `422`).
  Mirrored under `/api/u/{handle}` and the precon twin through the same `analyse_odds`.
  **Card roles are a grammar, not a list** (`analysis::roles`, issue #671): "ten ramp, ten
  draw, eight removal" is counted off each card's rules text through the **same clause grammar
  the bracket's signals read** — `analysis/signals/` (mod.rs the shared grammar, `bracket.rs`
  and `roles.rs` the predicates; the tutor role *is* `signals::bracket::is_tutor`), so a ninth
  role or a fifth bracket category extends that module rather than starting a third copy of
  "does this clause say X". Same stance as the bracket: **every predicate declines when unsure**
  (a land search to hand isn't ramp, "Whenever you draw a card" isn't draw, a target *you
  control* is a flicker not removal, `Hexproof` on its own line protects nothing but itself),
  the counted cards ride the response, and a card name is matched through `rules::own_names` /
  `answers_to` — never `facts.name` — so a reversible printing's `Name // Name` still answers.
  Maybeboards out, command zone in; both of those and the bracket count through the one
  `analysis::fold_by_name` seam (representative = smallest external id, so a precon and its
  copy answer byte-identically). The `card_roles` map is keyed by **printing**, because the
  deck page filters rows by the printing they hold; the per-role `cards` lists are capped, the
  counts never are, and `unclassified_count` is on the wire so the bars can't be read as a
  partition of the deck — and it holds **every** row, maybeboards included, because the list a
  page narrows by it shows them (the counts don't). Three route mirrors, like every analysis read.
  **The bracket estimate is a floor, not a verdict** (`analysis::bracket`): it reports the
  lowest of Wizards' rungs the deck's cards don't rule out and is **only ever 2, 3, 4 or 5,
  never 1** — bracket 1 (Exhibition) shares bracket 2's card restrictions and differs only in
  *intent*, so asserting it from a list would be inventing a fact, while bracket 5 (Unlimited)
  is "no restrictions" and a list *can* establish it. It answers `null` for every format but
  `commander`, the one the ladder is defined for. Only two categories decide the number: any
  mass land denial or more than six Game Changers is bracket 5, four to six Game Changers is
  4, one to three is 3, none of either is 2 (`exhibition_possible` is exactly `bracket == 2`).
  Extra turns and tutors are **reported and never decisive** — the extra-turn rule is about
  *intent* to take more than one (a caveat flags more than one such card), and no bracket
  limits tutors. **Fast mana is not modelled**: brackets 3 and 4 cap fast-mana Game Changers,
  but `game_changer` is a plain boolean and a hard-coded name list would reproduce Wizards'
  curation, so a caveat says so instead — unseen fast mana can only push a deck higher, so the
  floor holds. The rules version is on the wire: `BRACKET_RULES_AS_OF` + `BRACKET_RULES_SOURCE`
  ride every estimate as `rules_as_of`/`rules_source` — the date and URL of the Wizards
  announcement the encoded rules come from — and **are bumped together with the encoded rules
  whenever Wizards publishes a revision**; a pure rewording of our own descriptions or caveats
  with no upstream change does not bump them (`docs/operations.md` § Updating the Commander
  bracket rules).
  Game Changers are read off the catalog's `game_changer` column (Wizards' curated list,
  published on the card); the other three are a **grammar over oracle text**
  (`analysis/signals/bracket.rs`) built on `rules`'s `ability_lines`/`has_word` rather than a second
  copy of them — same stance as the construction rules, since a false positive can cost a player
  three brackets (one mass land denial card is 2 → 5): every predicate declines when unsure, and every counted card rides the
  response so the number can be audited. The ladder's labels **ship in the payload** instead
  of being mirrored client-side like the format table above: the panel that draws them doesn't
  exist until the response lands, so a mirror would buy nothing and could drift.
  **Pricing is the sixth analysis read** (`/pricing`, issue #672) and takes the same shape as
  the five: a `GET` on `AuthUser`, mirrored at `/api/u/{handle}/decks/{id}/pricing` through the
  one `analyse_pricing` core. Its `total_usd` **is** `summary.total_value_usd` — the same deck
  proper rows through the same `Valuation`, never a second fold — and `cheapest_total_usd` is
  that total minus the summed savings, so the three numbers can't disagree. **Cheapest is
  judged at the row's own finish split** (`usd × quantity + usd_foil × foil_quantity`), because
  the swap preserves it: the drops surface's cheapest-single-copy question would name a
  cheap-foil/dear-nonfoil printing for a nonfoil row and make the deck dearer, and a printing
  unpriced in a finish the row holds is no candidate at all. A **saving needs both sides
  priced** (a held printing unpriced in a held finish is a floor), ties stay on the held
  printing, and `null` is "unpriced", never `"0.00"`. Candidates come from
  `handlers/shared/cheapest.rs`, which excludes **folded foil-★** rows — their foil price is
  already on the base, so a star could only tie, and a swap that took the tie would land on a
  printing no grid shows; that seam is also the Secret Lair drops' "cheapest prints" total, so
  a change to what counts as a candidate moves both. The swap itself stays the existing
  `WritableUser` `PUT …/cards/{id}/printing` — "swap all" is that same write batched
  client-side (`useChangeDeckCardPrintingsMutation`, sequential, one invalidation), **never a
  new bulk write**, so "same gameplay card", the finish split and the count merge are validated
  in one place. Deck writes must invalidate the analysis query family
  client-side (`invalidateDeckAnalysis`, `['deck-pricing', …]` included); it doesn't sit under
  the `['deck', …]` key.
  **Combos are a dataset, not a grammar** (`/combos`, issue #683 — the ninth analysis read, three
  route mirrors like the rest): which cards go infinite together is a fact about *several* cards,
  so it is read off the synced Commander Spellbook database (`combos` + `combo_pieces`, keyed by
  **oracle id** — `CardFacts::oracle_id`, any printing matches), never a grammar over rules text.
  The provider is `spellbook/` and **only the mirror origin fetches upstream** (a ~650 MB JSON
  document, streamed through `spellbook::stream`'s splitter, never buffered); every other
  instance imports the origin's compact gzipped-JSONL re-serve (`/api/mirror/spellbook/combos`,
  `COMBOS_SYNC_ENABLED`); the origin itself asks upstream only every
  `COMBOS_UPSTREAM_INTERVAL_DAYS` (30 — their terms say sparse), a failed run retrying sooner — the Secret Lair stance, and like those two it is **never fatal to the
  sync tick** (the mirror answers 404 until its origin has imported once). Both paths write
  through the one `replace_combos` swap, as does the dummy seed. Four rules the read decides once (`classify`):
  maybeboards out, sideboard + command zone in; a `must_be_commander` piece counts only from the
  command zone of a format that leads with one (the same two `rules` answers the facets borrow — in a format without one such a combo is unreachable and never listed);
  a **template** ("any sac outlet") is always one missing card, so such a combo is never
  "complete"; `almost` (one card short) is filtered to the commander's colours. `available: false`
  is "no data synced", never "no combos" — the `token_parts` NULL stance. The bracket estimate
  deliberately does **not** read the table (its floor-not-verdict contract, `docs/tradeoffs.md`).
  Attribution is a term of use: every combo carries its `url`, every response its `source` +
  `source_url`, and the SPA panels name and link Commander Spellbook.
  **Suggestions are the analysis read with no public mirror** (`/suggestions`,
  issue #684): the cards the caller already owns that the deck could play — collection ∩ colour
  identity ∩ format legality ∩ not already in the deck — ranked by `cards.edhrec_rank` and grouped
  by role. It **reads the caller's collection**, so it is never mirrored under `/api/u/{handle}`
  or the precons, and it is honest about what the rank is: EDHREC's *global* popularity (the
  per-commander tables have no bulk export and would be a scrape), never synergy, and the first
  caveat on every response says so — the SPA keeps that line in view even collapsed. Every
  answer it needs is borrowed, never re-decided: the colour identity is the facets' rule over the
  loaded deck (`suggestions::deck_colour_identity` — the command zone's when
  `format_leads_with_command_zone` and it holds a card, else the union over the deck proper with
  the sideboard out; `None` = no colour filter, `Some([])` = colourless), legality is
  `legality::status_of`, the role is `roles::roles_of` (so "in deck N · you own M more" counts
  both sides with one grammar), and "already in the deck" is the shopping list's `identity_key`
  over **every** section, maybeboards included. A filter the server didn't apply is stated on the
  wire (`color_identity`/`format_key` null) and in `caveats`, never implied. **Bounded two ways:**
  the collection scan selects the narrow columns only and folds by identity, then only the
  `SCAN_CAP` most popular survivors are loaded in full for the role grammar — `candidate_count`
  stays exact, `scanned_count` says how many were classified, and every list on the wire is
  **ids into one `cards` pool** (a card filling three roles is serialised once; nine lists of
  full `Card`s was a body the analytics cache's memory bound couldn't hold). The body is memoised in
  `analytics_cache` under the holdings version, the price epoch and the day like value history,
  **plus a fingerprint of the deck's format + rows** (`read::deck_fingerprint`), because those two
  counters don't cover a deck edit; client-side it must be invalidated by **both** deck writes
  (`invalidateDeckAnalysis`) and collection writes (`holdingQueries`'
  `invalidateCollectionAnalytics` gate, collection-only), since the answer reads both. The "Add"
  on a suggestion is the add-cards box's own engine (`useDeckCardAdder`: automatic-by-type filing,
  optimistic counts, the existing absolute-count `PUT …/cards/{id}`), never a second way to file a
  card.
  **Every deck clone goes through one seam** (`decks::copy::insert_deck_with_cards`): the public
  copy, the owner's own duplicate (`POST /api/decks/{game}/{deck_id}/copy`, issue #674 — `load_deck`
  first, lands in the source's folder, answers a `Deck` header through `deck_header`; both REST
  routes and the MCP `copy_deck` share `copy::copy_deck_into_decks`, which trusts the
  `folder_id` it is given, so a caller only ever passes one read off a deck the caller owns — a
  public copy starts unfiled) and the precon
  copy (the REST route and MCP `create_deck`'s `from_precon`, both through
  `precons::copy_precon_into_decks`) and the **sealed pool** (`POST …/from-opening` and MCP
  `create_deck`'s `from_opening`, both through `decks::deck_from_opening_for`, issue #763) all
  write through it, so the deck cap, the transaction and the chunked insert are stated
  once (its section-and-card half, `copy::insert_sections_with_cards`, is also the snapshot
  restore's insert — never a second copy of it). A sealed pool is the `/open` core re-run (`catalog::product_opening_pool`, seed
  **required**, the opening's bounds before drawing) folded per card and finish, written as an
  empty `Mainboard` plus a `Pool` section flagged `is_maybeboard` — so the deck's summary,
  every analysis read and add-to-collection see only what was moved across — format-less (no
  Limited/Sealed format exists), with a description that qualifies it as one simulated
  opening and warns the cards aren't owned. **Worded, not guarded:** no marker column — once
  saved it is an ordinary deck, and add-to-collection would add its `Mainboard` cards as if
  bought; a deck-sourced clone also reads its sections through `copy::source_sections`. **The deck
  diff** (`GET …/{deck_id}/diff/{other_id}`, `decks::diff`) is a pure fold over two `DeckDetail`s
  that **folds by card name** across printings and finishes — the `analysis::fold_by_name`
  identity the bracket and mana base count by (not the precon copy's `push_folded`, which folds by
  printing id within a section for the `(deck_id, card_id, section_id)` unique constraint) — or a
  playset split across two arts reads as a removal plus an addition; a finish-only change is its
  own kind (`finish`), never hidden and never counted as a card change. Both decks are ownership-checked (either foreign is 404), maybeboards ride the
  per-section view flagged and stay out of the deck-wide `cards`/`summary`, and the SPA's wording
  lives in `web/src/lib/deckDiff.ts`; the panel keys its pick on `?compare=` so a comparison is a
  link (the first pick pushes history, a re-pick replaces it, and a `No comparison` item clears it),
  and an id the deck list doesn't offer is treated as no pick once the list has loaded.
  **Deck snapshots** (`…/{deck_id}/snapshots*`, issue #764, `handlers/decks/snapshots/`) freeze a
  deck's sections and cards into one versioned JSON text column (`deck_snapshots.payload`,
  `snapshots::payload` — each card carries its name) and are **private**: every route `load_deck`s
  first, then scopes the snapshot by that deck through the one `snapshots::load_snapshot` — a foreign
  deck, an unknown snapshot and **another deck's snapshot** (even the same user's) are all 404; reads
  (list, read, diff) are `AuthUser`, writes (take, restore, delete) `WritableUser`; nothing is mirrored
  under `/api/u/{handle}`, and no copy (owner duplicate, public copy, precon copy) carries one — the
  copy seam reads only sections and cards, so a new deck starts with none. `deck_id` cascades
  (`ON DELETE CASCADE`), so deleting a deck removes its snapshots. **Three origins, each with its
  own budget, in one place** (`snapshots::DeckSnapshotOrigin::budget` over `MAX_MANUAL_SNAPSHOTS`
  25 / `MAX_AUTO_SNAPSHOTS` 5 / `MAX_ASSISTANT_SNAPSHOTS` 5): `manual` (the owner's) — a 26th is a
  `422`; `auto` (a restore's undo) and `assistant` (before an MCP deck edit, issue #774) — never
  refused, each pruning the oldest **of its own kind only** (never the snapshot being restored), so
  a burst of assistant edits never prunes a restore's undo and a restore never prunes an assistant
  snapshot; an unknown stored origin reads as `manual`, the kind never pruned. `take_snapshot_in`
  is the only writer and locks the deck row first. The assistant snapshot
  (`capture::take_assistant_snapshot`, called only by the MCP seam — § MCP server) is
  **debounced from the DB alone**: in its own transaction, under the deck-row lock, it is skipped
  when the deck's newest `assistant` snapshot is younger than `ASSISTANT_SNAPSHOT_QUIET` (30
  minutes from that snapshot — a fixed window, not "quiet since the last edit"; a `created_at` in
  the future reads as recent), so concurrent edits take one between them and every instance
  agrees; its label is the fixed `ASSISTANT_SNAPSHOT_LABEL`; a capture that fails `validate` skips
  the snapshot (rolled back, prune included) instead of blocking the edit — a database error
  still fails it. The read and the diff
  build the snapshot as a `DeckDetail` (`view::snapshot_deck_detail` → `read::shape_deck_detail`, the
  deck read's own pure shaping; current header, synthetic negative section ids), and the diff is the
  existing `diff_decks` with the **snapshot as base** and the deck now as other — never a second
  diff. **Restore** (`restore::restore_deck_snapshot`, the pool wrapper of
  `restore_deck_snapshot_on`, which reads and writes only through the connection it is given — a
  savepoint under an MCP preview's transaction) is **one transaction, `touch_deck` first**:
  an `auto` snapshot of the current state (its undo, returned as `undo_snapshot`), then the
  deck's cards and sections deleted and the snapshot's written back through
  `copy::insert_sections_with_cards` — the section-and-card half of `insert_deck_with_cards`, so
  the insert is still stated once. It restores **cards and sections only, never the header** (id,
  name, format, description, folder, sharing stay), and a card that no longer resolves is
  **skipped and reported** by name, never a failed restore. A stored payload is data:
  `SnapshotPayload::decode` runs `validate` — refusing no sections or more than
  `MAX_SECTIONS_PER_DECK`, a blank or over-long section name, two names **exactly** equal (compared
  as stored, like the unique index — names differing only by whitespace are two sections, and the
  restore writes them untrimmed), a dangling section or a count past `MAX_CARD_QUANTITY` (and merges
  duplicate rows) — before anything is written. It must accept every state a live deck can be in,
  and `take_snapshot_in` runs the same `validate` on each capture: what it refuses is a `422` at
  take time (so a restore's undo refuses up front), never a stored row that later reads as a 500.
  Over MCP (§ MCP server) the four snapshot tools call these same cores after `load_deck`
  (`restore_deck_snapshot` previews by running the whole restore — undo snapshot and prune
  included — in a transaction it rolls back), and
  "what changed since" is `compare_decks` with a `snapshot_id` — the same `snapshot_deck_detail`
  + `diff_decks`, never a fifth snapshot tool or a second diff.
  **Adding a deck or a precon to the collection** (`POST /api/decks/{game}/{deck_id}/collection`,
  `POST /api/decks/{game}/precons/{slug}/collection`, and someone's public deck at
  `POST /api/u/{handle}/decks/{deck_id}/collection`) is the bridge *back* to the holdings
  surface — "I bought this" — and it is the collection importer's `merge`
  (`collection_import::merge_holdings`, the provider-less half of `reconcile_holdings`), never a
  loop over the per-card `PUT`: the foil-★ fold, the by-card aggregation and the one-transaction
  apply are stated once. It is **additive and not idempotent on purpose** (a second call is a
  second copy of the deck; the SPA's `AddToCollectionButton` confirms first — `docs/tradeoffs.md`
  §Decks has the rejected alternatives), skips a deck's maybeboards (the `needed`/`summary`
  split — the public-deck route through the same `deck_rows` read as the owner's), takes every
  board of a precon, and all three entry points share
  `decks::to_collection::add_rows_to_collection` — a fourth source belongs there, and lands in
  the per-user **`Import`** rate-limit class (`ratelimit/per_user.rs`'s `from_path` keys on the
  `…/collection` tail; its classification test pins both paths), because it does the import's work —
  the MCP `add_deck_to_collection`, behind the General-class `/api/mcp` path, charges that
  class itself (`ratelimit::charge_user_class`, § MCP server) and calls the deck and precon
  routes' cores (`add_deck_cards_to_collection` — for a public deck after the public route's
  `load_public_deck` — and `add_precon_cards_to_collection`). The MCP `compare_decks`,
  `get_needed_cards`, `get_buy_list`, `find_decks_with_card` and `get_shared_cards` are the
  diff, needed, buy-list, containing and shared-cards routes' cores (`diff_decks_for`'s steps and
  `diff_decks` — a snapshot side through `snapshot_deck_detail` — `needed_cards_for`,
  `needed_buy_list_for`, `decks_containing_for`, `shared_cards_for`), so they fold and skip
  maybeboards exactly as the deck page does.
  **The shopping list's demand mode is a parameter on the one fold** (issue #762): `demand=sum`
  (the default, issue #499's rule) or `max` ride `NeededParams` beside `NeedMode` into
  `needed_rows` — never a second fold — and reach `…/needed`, `…/needed/buy-list` and both MCP
  tools. A deck's demand for a group is always the sum of its own rows; `max` folds the decks by
  the hungriest: unscoped `needed = hungriest − owned` (`required` = that deck's demand), scoped
  `needed = this deck's demand − owned` — each deck judged alone because copies move, **not**
  `sum`'s `min(scoped, cross-deck shortfall)` share, which stays unchanged for `sum`. The rule is
  `needed/fold.rs`'s `shortfall`, unit-tested; the per-copy prices (`held_usd` averaged over the
  same demand lines, `cheapest_usd` the identity's floor) don't change with the mode — only the
  `needed` they multiply — and stay `null`, never `"0.00"`, when unpriced. **Cards shared across
  decks** (`GET …/shared-cards`, `handlers/decks/shared_cards.rs`) is the contention read beside
  it and reuses its pieces (`needed/scan.rs`: `owned_decks`, `deck_proper_rows`,
  `collection_supply`, `identity_key`, `representative`), never a copy: a card is listed only
  when it is **held at least once**, **two or more** of the chosen decks run it, and their
  summed demand exceeds the copies held — an unheld card is a purchase and a one-deck excess a
  shortfall, both the needed list's answers. Ownership folds by identity (oracle id, else
  name) — any printing, finishes combined — maybeboards skipped and sideboards counted, all
  three stated on the wire. The scope (every deck, a `deck_ids` list, or a folder — both is a
  `422`) is proved before any card read: the ids through one owned-deck query whose short
  answer is the deck routes' one `404 "deck not found"`, a folder through `folders::load_folder`
  (`404 "folder not found"`). Each contending deck carries its external `card_ids`, the join key
  a deck page uses to mark a contended row. The route is in the **Analytics** rate class
  (`from_path`'s `shared-cards` tail, pinned in its classification test) — the plain `needed`
  list stays General.
  Deck **import/export** (issue #389) lives in the sibling
  `deck_import/` pipeline: categories/boards become exact sections and a new deck is written
  whole, never through the `collection_items` reconcile engine. It reuses the lower provider
  throttling, foil, and card-resolution seams; imports are capped at 2000 source rows and return
  a lightweight deck header; Moxfield live URLs keep the collection import gate. The import is two
  halves — `plan_deck_import` (every check, the parse or fetch and the resolution,
  `deck_import::plan_deck_from_rows`: reads only) then `finish_deck_import` (the deck, sections and
  cards in one transaction on the connection it is given, `insert_planned_deck`, and the header
  read through it); `import_deck_for` is the two in a row. The MCP `import_deck` / `export_deck`
  call the same bodies (the two halves — a preview runs `finish_deck_import` in a transaction it
  rolls back; `deck_export_rows` + `render_deck_export`), the export paged by card rows.

## Binders

- **A binder is a container surface, like a deck — not a holdings twin** (`/api/binders/{game}`,
  `api/src/handlers/binders/`; tables `binders` / `binder_cards`). A slot has **no `user_id`**,
  so every route proves the binder is the caller's first — reads `load_binder`, slot writes
  `begin_binder_write` — and a foreign/unknown/other-game binder is a **404, never 403**, on
  every route. Reads take `AuthUser`, writes `WritableUser` (a read-only key is 403
  `read_only_credential`), all in the router's `private` group (no-store, General class).
- **One row is one physical copy in one slot.** `binder_cards.position` is the 0-based linear
  page slot (`0..MAX_BINDER_SLOTS`, 1,080) **or a cover pocket at a negative position** (see
  the cover page below), unique per binder; a page is `position / (rows * cols)` and is
  **derived client-side** — re-shaping (`rows`/`cols`, each 1–6) never rewrites a slot.
  `card_id` is the internal `cards.id`, **FK-less and orphan-tolerant** (a slot whose card is
  gone reads `card: null`, counts as a copy, values nothing and stays removable).
- **Every slot write is one transaction that locks the binder row by a write first**
  (`begin_binder_write`: `UPDATE binders SET updated_at` filtered on owner + game, then the
  load through that transaction — `begin_league_write`'s shape), so the occupancy read, "lowest
  free slot" assignment and the insert can't interleave with another writer on either backend.
  A placement is all or nothing (≤ 100 items; a filled slot 409, a repeated/out-of-range slot
  422, a full binder 422). A swap parks the source at **`i32::MIN`** (`cards.rs` `PARKED` —
  never a slot: it was `-1` until that became cover pocket 1) so the unique
  `(binder_id, position)` index never sees two rows on one slot.
- **The cover page is `binders.cover_slots` (0–12, `MAX_BINDER_COVER_SLOTS`; `0` = none, the
  default) display pockets in the same address space at negative positions**: cover pocket `i`
  (0-based) is `position = -(i + 1)`, so the cover is `-1..=-cover_slots` — no second table and
  no new route (place, remove, move/swap, reserve and clear all take a cover position). The shape check
  (`validate_position`: `-12..1080`) may run before the transaction; the bound against *this*
  binder's cover (`validate_slot`, a 422 naming its pocket count) is judged on the row read
  through the write transaction after `begin_binder_write`, so it can't race a PATCH shrinking
  the cover. **A cover copy is a full copy** — `card_count`, value, `unpriced_count`, the
  linked allocation / `not_in_collection` / `add_to_collection` / `missing_from_collection`,
  the containing lookup's `positions` (negative included) — no reader excludes it; the 1,080
  page-slot cap does not count the cover (≤ 1,080 + 12 rows). **A cover pocket is just a
  pocket**: it can be reserved by hand, by explicit position only (the same two-step bound).
  **A position-less placement reaches the cover only to fill a pocket reserved for that
  printing; a position-less reserve and the import never**: "lowest free slot" and "binder
  full" scan page slots only, and the import's "last taken slot" reads `position >= 0` (a
  binder holding only cover cards or cover gaps imports from 0; `start_position` is never
  negative), so the import never places or reserves on the cover. **A PATCH that shrinks the
  cover below a filled or reserved pocket is a 422** naming the pocket ("still holds a card —
  move or remove it" / "is still reserved — clear it") — never a silent hide or delete —
  and every PATCH runs under `begin_binder_write`, reading the occupied pockets through that
  transaction; growing it, and re-shaping the pages, move nothing. `BinderDetail.slots` stays
  ascending by position (the cover first, its **last** pocket first — clients key by
  position). **The list preview** (`binder_headers`): every filled cover pocket in cover order
  (`-1`, `-2`, …), else the first four filled page slots — still one or two small indexed
  queries per non-empty binder, the cover one only when `cover_slots > 0`. `cover_slots` rides
  `Binder`, `BinderDetail` and `CardBinderRef`, public reads included (it is shape, not
  collection data).
- **The SPA derives the cover view from `cover_slots`, like a page** (`web/src/lib/binderPages.ts`,
  `composables/useBinderPages.ts`): a cover position's page is the sentinel `COVER_PAGE` (never a
  numbered page — `pageCount`/`filledPageCount`/`nextFreeSlot`/`pagesLabel` read page slots
  only; a cover copy is worded "cover", e.g. "cover, page 3, 5"); a binder with a cover has one
  view before page 1, shown alone even on the two-page layout, linked as `?page=cover` and opened
  with no `?page=` (so its page 1 is an explicit `?page=1`; a coverless binder's links are
  unchanged and `?page=cover` there reads page 1). The cover layout rule (`coverColumns`: ≤ 3 in
  one row, else `ceil(sqrt(n))` columns) lives there once, shared by the open cover
  (`BinderCoverPage`), the shelf tile's display window (`BinderCover`, when the preview leads with
  a negative position) and the form's miniature. **The SPA never targets the cover without an
  explicit position**: only a clicked cover pocket sends one (`-1`…) — to place a card or, in the
  picker's "Leave a gap" mode, to reserve that pocket; a run steps to the cover's next free
  pocket (a reserved one counts as taken), then falls back to the position-less rule; "Add cards"
  and "Leave gaps" never aim there, and a position-less card the server drops into its reserved
  cover pocket leaves the run where it was. The open cover (`BinderCoverPage`) gets the reserved
  map and forwards every page cell's event (a gap's fill / reserve for another / clear included);
  the shelf tile's window shows a reserved pocket as empty (`preview` is filled pockets only). The
  cover is drawn in the binder colour — the same one inline-style exception (`lib/binderColor.ts`).
- **The SPA rearranges by intent, never by layout** (`web/src/composables/useBinderArrange.ts`,
  `lib/binderArrange.ts`): every rearrangement — rearrange mode's block move, removal (pockets
  kept or closed up) and "Close empty pockets", a pocket menu's "Shift from here…", "Add an empty
  pocket here" and "Remove/Clear and close up", and a single card's **insert** move — is one
  `POST …/arrange` carrying the op and the positions the user picked; the server lays the binder
  out and the detail is seeded from its answer (other binders go stale only when it `removed`
  copies). The cover is never part of it: cover pockets aren't selectable or shift sources/targets,
  and a single-card move with a cover pocket at either end always **swaps** through `…/cards/move`
  whatever the remembered Swap | Insert mode (`stores/binderPreferences.ts`; the landing spot says
  "Swap"/"Move here" there, "Insert here" only where it inserts). The landing spots a shift
  offers (`canShiftTo`: leftward over empty pockets only, rightward while the last card or gap
  fits) are affordance only — the server decides, and its refusal message is what the page shows.
  Removing more than one card and closing empty pockets are confirmed with exact counts first.
- **`linked` is fixed at creation** (the PATCH body is `deny_unknown_fields`, so sending it is a
  422). A **linked** binder's copies are the collection's, decided once in
  `binders/allocation.rs`: per `(card, finish)` *allocated* = slots across **all** the owner's
  linked binders of the game, *owned* = the collection's count for that finish (etched is held
  as foil). A placement whose new copies aren't covered is a **422 with `code:
  "not_in_collection"`** (`AppError::CodedValidation` — a wire contract) unless
  `add_to_collection`, which adds **exactly the uncovered new copies** (`uncovered_new_copies` —
  a slot already uncovered is never charged again) through the collection's own additive engine
  (`holdings_adjust::apply_delta_in`) **on the placement's transaction**, then pays the adjust's
  side effect (`bump_surface_holdings(Collection, …)`) after commit — never a hand-rolled
  collection write. Before reading owned/allocated, a linked placement write-locks the caller's
  collection rows for the placed cards (`lock_collection_rows`, a no-op `UPDATE`, ascending
  card id — the order every multi-row `collection_items` writer locks in) so two placements of one card into different linked binders queue. A **standalone**
  binder takes any card of the game and never reads or writes the collection
  (`add_to_collection` there is a 422); its copies never count toward the allocation.
- **Over-allocation is tolerated, never repaired.** Removing a slot or deleting a binder never
  touches the collection, and a collection that later shrinks deletes and refuses nothing: the
  owner's detail flags the excess per slot (`missing_from_collection`, `missing_slot_ids` — per
  `(card, finish)` the `owned` **most recently** placed copies by `binder_cards.id` (kept
  across moves and swaps) are covered, the older ones missing) and counts it
  (`summary.missing_count`). Newest-first is what makes the two rules agree: with the
  charging rule (an `add_to_collection` placement adds only its own uncovered new copies) a
  placement's own slots always read covered and **no other slot's flag moves** — so "added to
  your collection" is never answered with the new slot flagged (pinned exhaustively in
  `allocation.rs`'s tests and by `security_tests::binders::adding_a_copy_to_an_over_allocated_card_covers_exactly_the_new_slot`).
  The missing count is what matters; which older slot carries a flag is deterministic but
  arbitrary. Standalone: always `false` / `0`.
- **Public sharing is the deck model** (`handlers/sharing/binders.rs`): an `is_public` column
  (username-first `409`, on create and PATCH), `/api/u/{handle}/binders{,/{id}}` in the
  `public_holdings` group, every miss one `"binder not found"` 404. The public read shapes
  through the owner's `binder_detail` with `BinderViewer::Public`, which **reads no collection
  data** — `missing_from_collection`, `missing_count` and `fillable_count` are `null` — and a
  public binder lets the profile resolve (`user_has_public_binder`), shape unchanged.
- **The "you own" overlay on a public binder is the viewer's own collection, never the payload.**
  A signed-in visitor on someone else's public binder (`web/src/views/PublicBinderView.vue`;
  never on their own, never signed out) sees which printings their collection holds through a
  **separate authed read** of their own collection — the batched counts seam
  (`useOwnedCounts` → `POST /api/collection/{game}/owned`, chunked under its id cap) via
  `composables/useBinderOwnership.ts` + the pure `lib/binderOwnership.ts`. It matches the
  **exact printing** (a slot is a physical copy, like the containing lookup), splits the two
  finishes (etched is held as foil), caps the "you own N of M" count per printing at the copies
  held, and renders nothing until the counts have loaded. It reads filled slots only — a
  reserved gap is not a copy and the public read carries none, so it is never counted or
  marked. It is **never a field on the public
  binder payload**, which stays the same for every visitor (shared-cacheable); it rides the
  collection's own query key, so collection writes and the identity-change reset already cover
  it.
- **The containing lookup** (`…/containing/{id}`) matches the **exact printing** (a slot is a
  physical copy), not gameplay identity as the deck lookup does.
- **Reserved slots are their own table, never copies** (`binder_reservations`,
  `binders/reservations.rs`), left by a set/product import (below) **or reserved by hand**
  (`POST …/{binder_id}/reservations` — the same row, no kind column, so everything here applies
  to both). The manual reserve is **one `begin_binder_write` transaction**, all or nothing
  (≤ 100 items, the placement's batch check and card resolution): an explicit position — a page
  slot, or a cover pocket judged by `validate_slot` against the row `begin_binder_write` read
  (`reserve_in` takes the binder) — on a filled slot is a `409`, on a reserved slot it
  **replaces** that reservation in the same transaction (never two rows for one slot); a
  position-less item takes the lowest **page** slot neither filled nor reserved (the scan starts
  at 0 — never the cover; full = `422`, as the placement counts it); it stores the requested card's
  **grid row** (`COALESCE(folded_onto_id, id)`, the import's own choice, so a foil-★ reserves
  its base); it works in a linked **and** a standalone binder and **never reads or writes the
  collection** (a gap is not a copy — no allocation, no `add_to_collection`, no collection lock).
  A slot is **filled xor reserved xor empty**; anything that lands a
  card on a reserved slot — an explicit-position placement of *any* card, a move/swap target —
  deletes the reservation **in its own transaction**. A **position-less** placement item first
  takes the first still-unclaimed slot reserved for its **grid identity**
  (`COALESCE(folded_onto_id, id)` of the placed card equal to the reserved card's, so a foil-★
  fills its base's gap) in **display order** (`cards.rs` `display_order`: cover pockets first,
  in cover order `-1`, `-2`, …, then page slots ascending — never the `BTreeMap`'s numeric
  order, which would put `-2` before `-1`), else the lowest page slot neither filled nor
  reserved ("binder full" counts reservations as taken; an unreserved cover pocket is never a
  candidate). A reservation never reaches a copy reader — `card_count`, value, the
  allocation, `missing_*`, the containing lookup and the list previews read `binder_cards` only.
  The owner's detail lists them (`reserved`, `summary.reserved_count`); **the public read
  never** (`reserved: []`, `reserved_count`, `reserved_value_usd` and `reserved_unpriced_count`
  all `null` — in a linked binder a gap says what the owner lacks, which is collection-derived).
  The gaps' worth (`reserved_value_usd`) is folded from the very `reserved` rows the count
  counts, so the two agree: one copy of each at its card's cheapest non-etched finish
  (`valuation::cheapest_single_cents`, the "what a set lacks" rule), fillable or not, summed in
  cents, unpriced counted (`reserved_unpriced_count`) never $0 — `null` until one is priced, and
  never on the list header (`BinderResponse`, shared with the public list). Orphan-tolerant like a slot: a reservation whose card is
  gone is left out of `reserved` but still holds its slot (and still yields to a card landing
  there or a clear); deleting the binder cascades them.
- **The set/product import** (`binders/import/`, `POST …/{binder_id}/import`, its dry run
  `POST /api/binders/{game}/import/preview`, and `CreateBinderRequest.import`) reads its entries
  through the seams that already define them — a set's printings are
  `collection::set_grid_query` (the grid rows `collection/missing.rs` defines: a folded ★ is no
  printing of its own; one entry per printing), a product's are
  `ProductCardIndex::guaranteed_cards` (the `contains` section `CardSection::classify` decides —
  one entry per distinct card, in the finish the list states; a product with none, any booster,
  is a 422) — never a second definition. The order/fill/layout is the pure `import/plan.rs`.
  It is **one `begin_binder_write` transaction** written through the placement's own
  `cards::place_in` (so the linked cover, `add_to_collection` through `apply_delta_in` and the
  reservation release are the placement's) plus the reservations; a linked import write-locks
  the held rows of every entry's grid identity (`lock_collection_rows`, ascending) before
  reading owned/allocated, and covers each entry from the **free** copies (owned − allocated
  across all linked binders; a held ★ covers its base and is the copy placed; each copy used
  once; every entry's exact printing is matched before any grid-row fallback, so a fallback
  never takes a later entry's own copy). **The real import refuses exactly what the plan reports**: nothing placed or reserved,
  `fits: false` (never truncated to the slot cap), or `uncovered > 0` without
  `add_to_collection` (`not_in_collection`); the dry run writes nothing and runs the same
  planner (`apply::compute_plan`), unlocked. A **standalone** binder can only `fill: "all"`
  (`owned` would read the collection — 422), and `add_to_collection` needs a linked binder and
  `fill: "all"`. The import is the per-user **`Import`** class (`UserRoute::from_path`), the dry
  run **`Analytics`**; create-with-import charges `Import` in-handler
  (`ratelimit::charge_user_class`, `429` past it) and creates the binder on the import's
  transaction — a refused import leaves no binder.
- **Filling the gaps from the collection** (`binders/fill.rs`, `POST …/{binder_id}/reservations/fill`)
  is the import's cover over the reservations, never a second definition: one `Want` per
  reservation — an import's or one reserved by hand, alike (both store the grid row; there is
  no kind), **a reserved cover pocket included** — whose card resolves (an orphan is skipped and
  keeps its slot), in **display order** (`cards::display_order`: the cover's pockets first, in
  cover order `-1`, `-2`, …, then the page slots ascending — so when free copies are scarcer
  than one printing's gaps, the gaps a reader meets first get them, in the fill and its dry run
  alike, pinned by `binder_fill`), the regular finish asked first — the collection's **free** copies are the import's
  `import::inventory` (write-locked ascending after the binder lock on the real fill) covered by
  `Inventory::cover` (exact printing first, then the grid-row fallback; a held ★ fills its
  base's gap; each copy once). It is **one `begin_binder_write` transaction** written through
  `cards::place_in` at each reservation's own position (a cover pocket passes its
  `validate_slot` against the locked row's `cover_slots`; its linked cover check reads the same
  counts under the same locks, so it can't refuse what the planner covered; the reservation is
  released there), and it **never sets `add_to_collection`** — it adds nothing to the
  collection and pays no collection bump. **Linked only** (a standalone binder — which can now
  hold hand-reserved gaps — is a 422);
  nothing fillable is a `200` with `filled: 0` and nothing written (rolled back — not even the
  lock's `updated_at`). The owner's detail carries its dry run — each gap's `reserved[].fill_copy`
  (the exact copy the fill would place there: `{ card_id, foil }`, the printing's external id —
  a held ★ for its base's gap — looked up only for a grid-row fallback; `null` when none) and
  `summary.fillable_count` (= the non-null `fill_copy`s) from **the same `fillable_slots`**
  (`fill::fill_copies`), unlocked, queried only for a linked binder with a gap (`0`/`null`
  standalone, like `missing_count`) — and the **public read never does** (`fillable_count:
  null`, `reserved: []`: collection-derived). Per-user **`Import`**
  class (`UserRoute::from_path`, `…/reservations/fill`). The SPA's "Fill N gaps"
  (`BinderFillGaps.vue`, `useBinderReservations().fillAll`) shows only the server's count and
  confirms first; the detail is `staleTime: 0`, so a collection edit elsewhere refreshes it,
  and an in-app collection card write (`holdingQueries.ts`) marks every detail stale — the card
  modal edits the collection with the binder page open.
- **The gaps to buy are one definition** (`binders/gaps/mod.rs` `gaps_to_buy`): every
  reservation whose card resolves (an orphan is skipped, as the fill skips it) **minus, in a
  linked binder, exactly the gaps the fill could fill now** — the gaps with a `fill_copy`, read
  through the fill's own `fillable_slots` over `gaps_of` (unlocked), never a second cover: you
  don't buy what you own; a standalone binder never reads the collection, so all its resolvable
  gaps. They fold per reserved printing (the reservation's stored grid row, so a ★'s gap is its
  base's) into a copy count, in display order of each printing's first gap (`display_order`:
  cover first). Two readers, both `load_binder` first (foreign/unknown/other-game = the one 404)
  and neither writing the binder (its `updated_at` never moves): **the gaps' shopping list**
  (`GET …/{binder_id}/reservations/buy-list`, `binders/gaps/buy_list.rs`, `AuthUser`, per-user
  **Analytics** class) — the shared `BuyList` through `card_row_from_model` + `cap_rows` (one row
  per printing, `quantity` = its gaps, `foil_quantity` 0 — a gap has no finish — `products`
  empty, the 500-row cap and `truncated` as every buy list; § External ids) — and **adding them
  to the wish list** (`POST …/{binder_id}/reservations/wishlist`, `binders/gaps/wishlist.rs`,
  `WritableUser`, per-user **Import** class): "raise to at least" — per printing the wish list
  is made to want at least its gap count (regular + foil wanted together), only the shortfall
  added, as **regular** copies, so a repeat adds nothing (`already_wanted` /
  `skipped_fillable` on the wire). It writes through the wish list's own additive engine
  (`holdings_adjust::apply_delta_in` on `wishlist_items`, never a hand-rolled row write) in one
  transaction, cards ascending by internal id, committed only when a copy was added (else
  rolled back), then pays the adjust's side effect (`bump_surface_holdings(Wishlist, …)`) —
  the core `add_gaps_to_wishlist_in` takes the caller's connection and owes neither commit nor
  bump, so a preview can run it on a rolled-back transaction. Because it reads before it
  writes, its first statement takes the per-account lock (`auth::refresh::lock_user_session_state`,
  the reset's no-op user-row write), so two of these for one user serialise — a first-time
  printing with no wish-list row included — then it write-locks the rows it reads
  (`holdings_adjust::lock_holding_rows`, ascending; `lock_collection_rows` is that helper on
  the collection). Left open on purpose: an ordinary wish-list write (PUT/adjust/import — they
  don't take the account lock) *creating* a row for one of those printings concurrently can
  leave the wish list wanting more than the gaps, never fewer (the adjust is additive).
- **`reserved_only` confines a placement to the gaps** (`PlaceBinderCardsRequest.reserved_only`,
  the SPA's "scan into this binder's gaps" mode — a flag on `cards::place_in`'s `PlaceMode`,
  never a fork): every item must be position-less (an explicit `position` with it is a plain
  422, checked before anything is read and again in `place_in`) and takes the position-less
  rule's first step only — the first still-unclaimed slot reserved for its grid identity in
  display order; an item with none left is a **422 with `code: "no_reserved_gap"`** (a wire
  contract, counting every such item), all or nothing, never the lowest free slot. Everything
  else is the plain placement (the linked cover, `not_in_collection` / `add_to_collection`, the
  reservation released); the import and the fill pass it off.
- **Arranging the page order** (`binders/arrange/`, `POST …/{binder_id}/arrange`) treats a
  binder's **page slots** as an ordered list of pockets — each a card, a reserved gap or empty —
  and moves cards **and gaps together**, in one `begin_binder_write` transaction (shape checks
  before it; the occupancy read through it, after the lock). One tagged op per request: `move`
  (the pockets at `positions`, ascending, become one block at `to..to+k`; the rest of the span
  `min(first, to)..=max(last, to+k-1)` keeps its order, nothing outside it moves; an empty
  selected pocket travels as spacing; `to + k` past the last page slot 422), `shift` (everything
  at `from` or later by `to - from`; rightward overflow 422 naming it, leftward onto a card or
  gap in `[to, from)` **409** naming the first slot in the way), `remove` (empty the selected
  pockets — a card deleted, a gap cleared, an empty one fine; `close_up` also removes the
  pockets, everything after moving back by the selected pockets before it) and `compact` (pack
  everything at `from` or later, gaps kept). **Page slots only**: a negative position anywhere
  in the body is a 422 pointing at `…/cards/move`, and cover rows are never read or touched.
  The pure planner (`arrange/plan.rs`: occupied slots + op → deletions and an old → new
  mapping) is a **bijection** over the elements it keeps — a card never lands on a gap and a
  move never releases a reservation (only `remove` clears the ones selected) — pinned
  exhaustively against a naive Vec-of-pockets model. The apply (`arrange/apply.rs`) updates
  rows **in place** (`binder_cards.id` kept — the newest-first cover rule keys on it, so a
  `missing_from_collection` flag travels with its copy) in **two phases**, because the unique
  `(binder_id, position)` index is checked per row on both backends: park every moving row at
  `position - PARK_OFFSET` (`1_000_000`, clear of the cover and the swap's `i32::MIN`; chunked
  `IN` lists), then land each run of equal delta with one ranged `UPDATE` per table — a shift
  is one run, not a statement per row; both tables take the same mapping. It never reads or
  writes the collection (a removed copy just stops being allocated, like `DELETE
  …/cards/{position}`), and a plan that changes nothing is rolled back (not even the lock's
  `updated_at`) and answers `200` with zero counts. General class.
- **The SPA never adds to the collection on its own** (`web/src/composables/useBinderPlacement.ts`):
  a linked placement is sent without `add_to_collection`; a `not_in_collection` refusal (read
  off `ApiError.code`, never the message) parks the request and the picker asks "add it to
  this binder **and** to your collection?" — only that explicit yes resends it with the flag.
  A set/product import is the same rule (`composables/useBinderImport.ts`, both the import
  dialog and create-with-import): sent without `add_to_collection`; when the dry run already
  shows `uncovered > 0` (linked, `fill: "all"`) or the server answers `not_in_collection`, it
  stops on "Add N cards to your collection?" and only `confirmAdd` resends with the flag — the
  exact request the yes was asked about (a snapshot of spec + target; any change to either drops
  it), and the dry run feeding that decision is only ever the live form's (`plan` is null and
  submit/yes blocked while it is mid-debounce or fetching). A reserved pocket's "Place this
  card" is the ordinary placement at that pocket, sent without `add_to_collection` (its consent
  included): a gap with a `fill_copy` places exactly that printing and finish (a held ★ for
  its base — what the pocket's "In collection" promised; no other finish tried, and a
  collection that changed meanwhile gets the usual yes), never the fill route (the `Import`
  class); one without places the gap's own card, and in a linked binder an uncovered finish
  tries the printing's other finish once before asking, the yes for the finish first
  intended. A pick into a slot the user didn't choose goes out **without a `position`** — the
  server's own rule places it (its grid identity's gap, else the lowest free slot), never a
  client copy of that rule — and the slot is read off the answer; a clicked pocket is sent as
  that position and wins, and the next free slot skips gaps. The picker's **"Leave a gap"**
  mode (`composables/useBinderGapReserve.ts`) always sends its target as an explicit position
  and has no finish and no consent step — a gap never touches the collection.
  The scan page's binder destination is the same rule (`composables/scan/binderWriter.ts`): a
  placement goes out without `add_to_collection`; a `not_in_collection` refusal keeps the card
  tentative and asks "add it to this binder **and** to your collection?" — only that yes
  (`useScanSession.approveCollectionAdd`) resends that one card with the flag. The page's
  "Also add scanned cards to my collection" switch (shown only for a linked binder, off by
  default, reset on every destination change and never persisted — not in `scanPreferences`, not
  in the `?to=` key) is the user's explicit yes for the session's later placements; the flag is
  never sent to a standalone binder.
  Pages are derived client-side only (`lib/binderPages.ts`, reserved slots counted via
  `usedPositions`, so trailing gap pages are reachable); a placement or removal marks every
  other binder's detail stale (the missing flags span all linked binders) and a placement that
  added copies runs the collection's own invalidation (`composables/binderQueries.ts`). The
  cover colour is the one inline-style colour (`docs/design-system.md`).
- **The SPA's gap actions are the gaps-to-buy endpoints, nothing else**
  (`web/src/composables/useBinderGapActions.ts` + `components/binders/BinderGapActions.vue`,
  owner's page only — a public read has no `reserved_count`, so nothing renders): "Buy gaps" is
  the one shared `BuyListDialog` with a binder `source` (`['binder-gaps-buy-list', game, id]` →
  `getBinderGapsBuyList`), fetched only when the dialog opens (the read is Analytics class) and
  never a second dialog or a hand-built store URL (stores are `lib/bulkBuy.ts`); its note and
  empty line say what a linked binder's list leaves off (the `summary.fillable_count` gaps "Fill
  N gaps" places). "Add gaps to wish list" is confirm-first (the question says one copy per gap,
  already-wanted copies count, fillable gaps left off, the binder and collection untouched), then
  one `POST …/reservations/wishlist` whose success runs the wish list's own
  `invalidateWishlistData` in the mutation (`useAddBinderGapsToWishlistMutation` — never a
  hand-listed key, never a binder or collection invalidation); the dialog then words the
  answer's counts (`gapsWishlistMessage`) with a link to the wish list, and a refusal closes it
  onto the page's status line. Every "scan into …" link (the binder toolbar's "Scan cards" — the
  scan page's "Only fill reserved gaps" switch narrows it to the gaps; the gap row has no scan
  link — the collection and wish-list landings) is `components/collection/ScanCardsLink.vue`
  over `lib/scanDestination.ts` `scanRoute` — never a hand-typed `?to=`.
- **The MCP binder tools ride the routes' own cores — never a second read or write path**
  (`mcp/tools/binders/`, § MCP server for the counts, budgets and consent wording). Reads (General
  class): `list_binders` = `read::user_binders` (the list's body, `binder_headers`; ≤ 100 a game,
  all listed, the description cut to 200 characters like `list_decks`), `get_binder` =
  `load_binder` + `binder_detail` with `BinderViewer::Owner` — its `summary`, the per-copy
  `missing_from_collection` and each gap's `fill_copy` / `fillable_count` are the detail's own
  (the fill's dry run), never recomputed; the tool only reorders the slots into reading order
  (`display_order`), adds a 1-based `at` locator (`"page P, pocket K"` from `rows × cols`,
  `"cover, pocket N"` for a negative position — `tools::binders::at`), splits `cards` / `gaps`
  (`show`), pages each (`page` / `limit` ≤ 250, exact `total`), and counts the slots and
  reservations whose card left the catalog (`unknown_cards` from the detail's own `card: null`
  slots, `unknown_gaps` = `binder_detail_with_orphans`' count over the very reservation rows
  the detail read — never a second, later read) instead of listing them. `find_binders_with_card` =
  `containing::binders_containing_for` with `BinderCardMatch::AnyPrinting` — a **parameter** on
  the one containing core (the printings resolved first through `identity_printing_ids`, then
  one `binder_id IN … AND card_id IN …` slot read; no per-binder or per-row query), the REST
  route still `Printing` — listing per binder the exact printings found, their copies and ≤ 25
  locators each (`at_omitted` counts the rest); copies only, never a gap. `get_buy_list`'s
  `binder` source = `gaps::buy_list::binder_gaps_buy_list_for` (Analytics, `rate::BUY_LIST`).
  Writes (both in `is_write_tool`, both previewable, both the per-user Import class charged
  in-tool after the shape checks — `rate::BINDER_FILL` / `BINDER_WISHLIST`, previews included):
  `fill_binder_gaps` = `fill::fill_reservations_on` (the fill route's body up to its answer,
  generic over the connection: on the pool its own transaction, on a preview's transaction a
  savepoint under it through `begin_binder_write`, which takes any `TransactionTrait`; the answer's
  detail is read through the same connection), `add_binder_gaps_to_wish_list` =
  `gaps::wishlist::add_gaps_to_wishlist` (a preview: `add_gaps_to_wishlist_in` on the rolled-back
  transaction — no `bump_surface_holdings`). The gaps to buy stay `gaps::gaps_to_buy`'s one
  definition for both. A foreign or unknown binder is the cores' one "binder not found" on every
  tool. Pinned by `security_tests::mcp_binders`.

## Preconstructed decks

- **Preconstructed decks** (`/api/games/{game}/precons*`) are the **catalog** side of the deck
  idea, not a second user surface: rows derived from MTGJSON's per-set `decks[]` during the
  sealed sync (`mtgjson::precons` — the same fetch, the same parse, and the same
  `model::Indexes` the membership + composition passes use; a fourth copy of any of the three
  would re-walk a 600 MB document for data that already arrived). So the three reads are
  anonymous and live in the router's **`public`** group beside `products`, and the writes —
  copying one into your decks, and adding its cards to your collection — are authed under
  `/api/decks/{game}/precons/{slug}/{copy,collection}`.
  The tables are **rebuilt wholesale** every sync, so a row id is not stable and never reaches
  the wire: **`slug` is the identity**, derived deterministically (sets walked in sorted order,
  numeric suffix on collision) — a change to how it's derived needs a `DERIVATION_VERSION` bump,
  since the sync is otherwise ETag-gated. **A deck upstream has a product for but no card
  list yet rides `mtgjson::precon_overlay`** — a committed file of decklists derived *as if*
  MTGJSON had listed them, merged **after** the real walk so an upstream row always wins the
  base slug. MTGJSON does ship such dangling references: `SLD`'s Secret Lair Commander Deck
  Hatsune Miku declares `contents.deck = [{name: "Hatsune Miku"}]` and `cardCount: 100` with no
  such deck in `decks[]`. An entry **retires itself** — it stands down as soon as a derived row
  in that set carries its TCGplayer product id *or* its name (two tests, because upstream can
  publish a list without the `sealedProductUuids` link, or under a name we didn't predict), so
  the file shrinks by deletion at leisure and never shadows real data. Name the entry what
  upstream will (the dangling reference's own name, not the product's retail one) or the slug
  moves under a live URL when it lands. It's **data, not a second derivation** — an entry becomes
  an ordinary `RawPrecon` and travels the one ingest path — so it needs no facet/pricing work,
  but its content hash rides `DERIVATION_VERSION` (`derivation_version()`), or an ETag-gated sync
  would never pick up an edit. Transcribing one is the careful part: `deck_cards` addresses a
  **printing**, so where the publisher names a set but no collector number, take that set's plain
  printing (black-bordered, non-promo, no frame effects) — the fancy treatments are the
  collector-booster variants, not what a precon ships. The browse tile's facets (`card_count`,
  `color_identity`, `face_card_id`) are folded **at ingest** into columns, by the deck list's
  own colour rule (command zone if there is one, else the mainboard, never the sideboard) —
  a public CDN-cached list must not pay a per-row card scan, and the two must not disagree.
  The tile's **price is the one facet that is a column but *not* ingest's**: card prices move
  on ticks the ETag-gated rebuild doesn't run on, so the rebuild writes `price_cents` NULL and
  `catalog::precon_values::refresh_precon_values` re-folds it from the live prices every sync
  tick + once at boot on the no-sync path (the `cards.folded_onto_id` model — both wirings are
  load-bearing, and no `DERIVATION_VERSION` bump was needed because derivation never computes
  it). It folds the deck proper through the shared `Valuation` — the same fold as the detail's
  `summary` — so the tile's `price_usd` and the page can't disagree, `sort=price` is a plain
  `ORDER BY … NULLS LAST`, and NULL stays "unpriced", never `$0.00`. The deck list's
  `value_usd` is the same idea per user (`deck_values_by_deck`, in the `deck_headers` seam).
  The browse is a set-tile **landing** (`/decks/{game}/precons`, the deck mirror of
  `/cards/{game}`, whose tiles **nest a set's related sub-sets** the way `groupSets` nests them
  there) and **three route shapes**, each offered only the groupings that answer something
  (`?view=`, validated against *that route's* option list — a mode a route hides can't be
  reached by hand-writing the query either): `/precons/all` groups **by set** (default) or not
  at all, since the type split pours every set's decks into ~40 buckets and loses the one
  landmark a precon has; `/precons/sets/{code}` groups **by type** (default) or not at all —
  136 of 295 sets ship more than one deck type, and by-set on one set is a single group;
  and `/precons/sets/{code}?related=1` — the landing's grouped "All N decks" link, spanning the
  set's whole catalog group through the shared `load_group_set_codes` seam — offers all three,
  defaulting to **by type**, because it is the one shape holding several sets. All read through
  **one filter builder** server-side
  (`filtered_query`; MCP `search_precons` reads it too, through the browse's own `precon_page`
  core), so a filter can only change the layout, never the matches; a grouping may
  reorder (by-type leads with the biggest category), which is why the test that pins this
  compares deck *sets*, not sequences. The nav registry carries precons in **Catalog**, not
  "Your library" — published game data, like a card — and it's the one item whose landing
  (`/precons`) and per-game rows (`/decks/{game}/precons`) sit under different prefixes, so both
  come from `lib/precons.ts`'s `preconsPath`.
  A precon row is a **single finish**, and a board may list one printing in **both** (every
  Jumpstart theme, every bundle land pack): two rows by design, since the ingest keys on
  `(card, finish)`. Everything that turns those rows into *deck* rows must therefore **fold by
  card** — `deck_cards` is unique on `(deck_id, card_id, section_id)`, so emitting the pair
  separately isn't a duplicate tile, it's a failed insert and a 500 on the copy. Both sides do
  it (`precons::copy`'s `push_folded`, `web/src/lib/precons.ts`), which is also what makes the
  page and the deck you copy from it show the same counts.
  **Board → section is decided once, in the copy**: the command zone becomes a section named
  exactly `Commander` and the sideboard exactly `Sideboard`, because those spellings are what
  `decks::analysis::rules` reads a deck's zones off, and the mainboard is filed through
  `deck_import::categorize::preset_section` rather than a second copy of that table. A precon
  row is a **single finish** (that's how a decklist reads) and folds into the deck card's
  regular/foil pair. The copy rides `decks::copy`'s `insert_deck_with_cards` seam — both copies
  hold internal card ids already — and only ever sets a `format` the deck *type* states
  (`Commander Deck` → `commander`; a type that states no format gets none, or the page would
  judge a 30-card theme deck against Commander's rules).
  **A Secret Lair drop is not a preconstructed deck** and never reaches this surface: MTGJSON
  files one under a set's `decks[]` because a drop is a fixed card list, but that's a
  *product's contents* — nothing in it is a deck anyone plays. `mtgjson::precons`'
  `NOT_A_DECK_TYPES` drops them **at derivation**, before card resolution and before a slug is
  claimed (a same-named drop walked first would otherwise take the base slug and push the real
  deck onto `-2`), so no count can disagree with a listing — facets, the landing's per-set tile,
  the browse totals and the group headings all count the same rows. They were 712 of 2,986 rows
  and buried `sld`'s 8 real precons. A drop is already modelled properly on the sealed side, as
  a product with `sealed_contents`. Excluding a category is a derivation change, so it needs a
  `DERIVATION_VERSION` bump like any other. The SPA **mirrors** the board vocabulary in
  `web/src/lib/precons.ts` (tests pin both sides, like `lifeLayout.ts`) and adapts boards into
  sections so the precon page renders through the *deck* display engine, not a second one.
  The reader's own holdings ride that page too (issue #707): the "you own N / want N" chips
  come from `composables/useDeckOwnership.ts`, the overlay the owner deck page reads, over the
  adapted entries — a second, authed request that is empty while signed out, never a per-user
  field on the public, CDN-cached precon payload. **The same holds for "what can I build"**
  (issue #762): how much of each precon the caller's collection holds is the separate authed
  collection read `GET /api/collection/{game}/buildable/precons` (+ `…/{slug}`, `…/{slug}/buy-list`;
  § Collection and wish list), which reads the browse's own `filtered_query`
  (`precons::filtered_precons`) and dresses its rows through the browse's `dress_tiles` — the
  public routes are untouched (a test pins their tile keys and cache header, signed in or not).

## Preconstructed-deck stats

- **One population, the browse's.** `GET /api/games/{game}/stats/precons`
  (`handlers::precons::stats`) reads its decks through `precons::filtered_precons` with no
  filter set — the one `filtered_query` every precon listing reads — so `deck_count` is the
  browse `total` and no stat counts a deck the listing doesn't (pinned by
  `security_tests::precon_stats`).
- **Deck proper, folded by card, basics out.** The card folds read only the command zone and
  the mainboard (`precons::DECK_PROPER_BOARDS`, shared with "what can I build"; never the
  sideboard). A precon row is one finish of one printing, so the staples fold **by card** —
  `decks::identity_key` (oracle id, else name) over every printing and both finishes — and
  count **distinct decks**, not copies (one deck reaches the fold in one call,
  `CardFold::add_deck`); basic lands are left out through `decks::is_basic_land_printing`, the
  deck analysis's test (the first face's line for a reversible printing, the seam
  `collection/buildable/fold.rs` reads too). The valuable-printings list keeps the row's grain
  and prices it at the finish shipped — `catalog::precon_values`' convention.
- **Unknown is never zero.** A deck with no release date, colour identity, linked product,
  MSRP or estimated value lands in an explicit unknown bucket (`year: null`,
  `color_identity_unknown`, `no_product` / `shared_product` / `no_msrp` / `unpriced` — every
  deck in exactly one value bucket, judged in that order); an amount or ratio that cannot be
  known is `null`. The value is `precon_decks.price_cents`, an estimate from today's singles
  prices (priced at $0 ≠ unpriced), and MSRP is the curated `products.msrp` — worded as such on
  the wire. **A product is compared only against a deck that is its sole link:** `product_id`
  is the first sealed product upstream lists for the deck, which can be a multi-deck box or kit,
  so a product linked by more than one deck of the population is never compared (its decks are
  `shared_product`); the remaining caveat — the one linked product may be a premium/collector's
  SKU — is stated on the wire and on the page.
- **Computed once per price epoch and precon catalog version, the same for every visitor.**
  One body per game, memoised in-process (`stats/cache.rs`, `AppState::precon_stats`) under the
  game's analytics price epoch + `precons::precon_catalog_version` (`MAX(precon_decks.id)`),
  `BODY_TTL` as the backstop, single-flight per game. The fold's reads are separate statements,
  so it re-reads the version after them: unmoved = kept (when it is the key's); moved = folded
  once more; moved again = a torn body, served to its own request with `Cache-Control:
  no-store` (no `ETag`) and never kept (`stats::compute_consistent`, `cache::Snapshot`). No auth extractor, no parameter, public catalog cache group (CDN +
  `ETag`), per-IP `PublicCatalog`. The reads stay bounded (header rows, products by id, the
  deck-proper rows a chunk of decks at a time); never a per-row subplan. Not an MCP tool.
- **The card fold reads each referenced card once** (`stats/load.rs`): one semi-join for the
  narrow columns of every card the game's deck-proper rows name, then the mapping rows alone a
  chunk of decks at a time — never `precon_deck_cards JOIN cards` per chunk (Postgres hashed
  the whole `cards` table for each). Deck rows reach the fold in `(deck, board, card_id,
  foil)` order, spelled out, because an identity's display name is the first one met and
  breaks staple ties — unordered, the answer followed the backend's join.
- **A page on the stats hub.** `/stats/{game}/precons` is the `precons` entry of
  `web/src/lib/statsPages.ts`' `STATS_PAGES` (its path `statsPagePath`, its heading the
  registry's title and description through `StatsSubpageHeader`, its trail Statistics → game)
  and of `sitemap.rs`' `STATS_PAGES` — listed there once, never in a second loop. Like the
  Commander landscape (`Page::CommanderStats`) and unlike its
  shell-only siblings it keeps a server-rendered head (`Page::PreconStats`, ported from
  `preconStatsPageMeta` and pinned by the golden fixture). It is not an almanac page: the
  almanac's eligibility seam and catalog-epoch memo don't govern it.

## Price alerts and release heads-ups

- **Price alerts** (`/api/alerts*`, issue #525): the REST routes **and** the delivery
  **channels** are **session-only** (`SessionUser` — never an API key or OAuth token: the
  channel settings hold delivery credentials) and **allow-listed out of the OpenAPI doc** (an
  account/session-flow surface, like username/currency). The alert **rules** — and only the
  rules — are additionally reachable through the four MCP tools (`list_price_alerts`,
  `create_price_alert`, `update_price_alert`, `delete_price_alert`; `mcp/tools/alerts/`,
  § MCP server), which call the REST handlers' own cores (`alert_rows_for` +
  `build_alert_responses`, `create_alert_for`, `update_alert_for` / `delete_alert_for` after
  `load_alert`), so the validators, the 500-alert cap, ownership (foreign = not found) and the
  re-arm on a changed condition hold unchanged. The channels (`/api/alerts/channels*`: the
  Discord webhook URL, the Telegram bot token and chat id, the email opt-in, and the release
  heads-up opt-ins on the same row) are **never** readable or writable through MCP in any form:
  a tool reports only `delivery_status_for`'s booleans (enabled **and** configured — the
  `notifications::deliver_to_user` gates, also restated by `test_alert_channels`; keep the three
  in step) and the app's alerts URL; no credential, chat id or email address may appear in a
  tool result (`security_tests::mcp_alerts` pins it). The engine is
  `crate::alerts` (evaluation) + `crate::notifications` (Discord/Telegram dispatch); email
  reuses `email::Emailer`. It's **edge-triggered**: fire once on the rising edge, re-arm when
  the price crosses back — don't make it re-notify every tick. Evaluate against the **live
  price column** on `cards`/`products` (compare in cents via `valuation::price_cents`), not the
  history tables; targets are stored by internal id and are orphan-tolerant. A user-supplied
  Discord webhook URL is **host-allow-listed** (`notifications::validate_discord_webhook_url`)
  at save **and** send, and dispatched over `AppState::notify_http` (**redirects disabled** +
  timeout) — an SSRF guard; don't route it through the redirect-following shared `http`.
  The webhook URL + Telegram bot token are **credentials**: keep them redacted in `Debug`
  (`alert_channel::Model` hand-writes it). Email is **off by default** (`ALERTS_EMAIL_ENABLED`,
  costs money at scale) and additionally needs `RESEND_API_KEY`. The evaluator scales to
  millions of alerts by **keyset-paginating** the armed set (memory is O(batch), never "load
  every alert + target") and **narrowing** each pass by a `since` cursor to alerts whose own
  row or whose target's `updated_at` changed. That narrowing is correct **only** while every
  live price write bumps the target's `updated_at`: the catalog upsert's "changed guard" does
  (bumps on a real datum change), and `scryfall::enrich_foil_variant_prices` was fixed to stamp
  it too (★-variant foil prices arrive only through that path) — **any new writer of
  `cards`/`products.price_usd*` must bump `updated_at` or narrowing silently misses fires.**
  The same column is the sitemap's card/product `<lastmod>` (§ SPA documents, SEO and
  sitemaps), so the converse binds too: **never stamp it wholesale** (an unguarded upsert, a
  sync touch) — that would make every sitemap URL say "today" and over-scan every alert alike.
  Two more couplings: an undelivered met alert is `touch`ed so the retry-next-pass contract
  survives narrowing, and the `since` cursor advances **only** when `evaluate_all` returns
  `true` (a mid-scan DB error must re-scan, not skip).
- **Release heads-ups** (`crate::release_alerts`, `RELEASE_ALERTS_ENABLED`) are two per-user
  opt-ins on the **same `alert_channels` row** (`sld_release_enabled` / `set_release_enabled`,
  both default **off** — subscriptions, unlike the channel on/off flags that default on) that
  fire a **day-before** heads-up over the shared channel fan-out
  (`notifications::deliver_to_user`, extracted so price alerts and release alerts deliver
  through one path — don't re-fork it). **Edge-triggered via the `release_notifications`
  ledger**, one row per `(user, kind, ref_key)` written **only on successful delivery** (an
  undeliverable heads-up retries next pass, same latch-on-delivery contract as price alerts).
  Dates are **derived, not newly ingested**: a Secret Lair drop's date is the earliest
  `released_at` among its cards grouped by the runtime drop table; a set's is
  `card_sets.released_at`. Regular sets are **one notification per theme** — top-level only
  (`parent_set_code IS NULL`), a curated set-type allow-list, non-digital, never `sld` (drops
  handle that per-drop). **`box` is on that allow-list on purpose:** The Zeta Set (`slz`) is a
  Secret Lair-line release Scryfall filed as its own top-level `box` set — no parent set, no
  cards in `sld` — so the per-drop path (which reads `sld` cards only) never sees it and the
  set path is its only heads-up; the `sld`-parented spin-offs (`slu`, `slc`) stay out via the
  top-level filter, and every other top-level `box` set in the catalog released before 2023.
  **A set the set path admits whose code carries the family's `sl` prefix is a Secret Lair
  release of its own** (`ReleaseKind::SecretLairSet`, MTG only): linked to its own set page and
  delivered to **either** opt-in, worded per recipient — a Secret Lair release to anyone holding
  that opt-in, a new set to a set-only subscriber. A user holding both flags gets it once per
  pass (one `OR` audience query over their single `alert_channels` row) and once ever (the
  ledger is keyed by the release, `set` / code, not by the opt-in that matched). The prefix
  only ever *upgrades* a set that already passed the filters; it never rescues one they drop
  (`slci`).
  Session-only channel settings, like price alerts' channels (no MCP tool touches them); the
  two flags ride the `AlertChannels` DTO, so they're already in the OpenAPI
  `INTENTIONALLY_UNDOCUMENTED` group.
  **What counts as a release is decided once, in `catalog::releases`** (issue #679) — the set
  predicate (`announceable_sets`), the `sl`-prefix upgrade (`is_secret_lair_release`) and the
  per-drop date derivation off `sld` alone (`sld_drops_releasing`) — and **two surfaces read
  it**: the alert engine above, and the public **release calendar**
  (`GET /api/games/{game}/releases?from&to`, `handlers/catalog/releases.rs`; the SPA's
  `/releases/{game}`, a month view). The calendar is the page behind the heads-ups, so it must
  list exactly what they would notify about — a second filter on either side is the bug. It is
  a *fact page*: every date is the catalog's own — with one qualified exception, a drop's
  `sale` (the **usual** Secret Lair pre-queue and sale-start instants: 9 a.m.
  `America/Los_Angeles`, the queue an hour earlier), Wizards' convention applied to the
  drop's **first** catalog date by `catalog::releases::secret_lair_sale_schedule` (it lives
  beside the release definition and only the calendar reads it — the heads-ups don't),
  gated to a **Monday, or a date on the curated confirmed-sale-days list**
  (`SECRET_LAIR_OFF_MONDAY_SALE_DAYS`, issue #750 — an off-Monday date joins only when
  Wizards' own announcement puts a regular online sale on the Secret Lair storefront that day,
  never a convention/promo item; date-keyed, so another drop first dated that day shares the
  schedule; any other day is `null` — declines when unsure), given only when the
  listed `released_at` is the drop's `first_released_at` (a window holding only a drop's
  later straggler cards gets `null`, never a countdown to a sale that already happened —
  so `sld_drops_releasing` reads a drop's cards up to `to` with no lower bound, judging
  membership and `released_at` on the in-window ones alone), drops only (never a set, `slz`
  included), computed without the clock, and worded as "usual" wherever shown (the SPA shows one
  countdown per sale instant over the drops sharing it — `monthItems` — and it hides at the
  start; it never claims stock). Beside it, `sale_time_unknown` (decided in the same
  `release_calendar` spot, no clock) is `true` exactly when a drop is listed on its **first**
  date and the schedule declined — `false` for a drop with a `sale` and for a straggler
  listing (that sale already happened; it isn't unknown); the SPA words it as "sale time not
  known" on an upcoming drop and MCP `list_releases` sends it only when `true` — never "no
  sale" or "no queue" — nothing per-user rides the read (CDN/ETag
  cached in the public group; the SPA asks for a **month-aligned** window so one URL serves a
  whole month), a set nests the precons and sealed products of its whole catalog **group**
  (root + `parent_set_code` children — a Commander precon lives in the `…c` child), a drop's
  products are attributed through the cards they **contain** (never by name or date — a
  superdrop releases many drops on one day), and nothing on it words a spoiler or a preview.
  The nested `Set` is the `/sets` payload dressed the same way (`has_subtypes`, the folded
  `card_count`), so a set can't publish two counts. The "get a heads-up" button deep-links to
  `/alerts#release-headsups` (`RELEASE_HEADS_UP_ANCHOR` in `lib/releases.ts`, the id the
  alert settings' release section carries; the router scrolls a hash on a new page to its
  element).

## Thermal printers

Pairing a 58 mm thermal token printer (an ESP32 board; the reference device is the M5Stack
ATOM Printer, 384 dots) to an account and the print queue it polls (`PRINTERS_ENABLED`, off
by default; domain `api/src/printers/`, handlers `api/src/handlers/printers/`, the device
protocol in [`api-contracts.md`](./api-contracts.md#thermal-printer-device-protocol), the
why in [`tradeoffs.md`](./tradeoffs.md#thermal-printers)). The printer is the first
**paired-device kind**: pairing, the device credential, the long-poll wake-ups and the prune
are the shared seam `api/src/devices/` (+ `api/src/handlers/devices/`) over
`devices::DeviceKind::Printer`, whose rules — every device-table query names its kind, codes,
secrets, tokens and ids never cross kinds — are in [Life-counter devices](#life-counter-devices),
the second kind; [Card displays](#card-displays) are the third. The printer's wire contract did not change with the move.

- **Off means absent.** `Config::printers_enabled` gates every `/api/printers…` route
  (none registered → 404, the OAuth/mirror precedent) and the six MCP
  printer tools (`mcp::server::tool_list_for` drops them: neither listed nor callable — an
  unknown tool). The delegated-credential routes (list, print, preview, test print, raw
  raster, the job list, cancel, and the slips' catalog, preview and print) are in OpenAPI under "Printers" (documented as opt-in, 404
  when off); the session-only routes (pairing preview/approve, rename/unpair) and the device
  routes keep their `INTENTIONALLY_UNDOCUMENTED` rows. `/api/config`'s `printers_enabled` is
  display-only. The short-period device prune (`devices::prune::run`, the print-queue pass
  included) is **not** printer-only: it runs while **any** device feature is on
  (`PRINTERS_ENABLED`, `LIFE_DEVICES_ENABLED`, `CARD_DISPLAYS_ENABLED`; see
  [Life-counter devices](#life-counter-devices)).
- **The `tcgp_` token is the device routes' only credential, and they accept nothing else.**
  `printers::extractor::PrinterDevice` (a wrapper over `devices::extractor::authenticate`
  with kind `printer`) resolves `Authorization: Bearer tcgp_…` (through the one
  `auth::bearer::bearer_token` parse) to its device row by SHA-256 **and kind**; a session JWT, a
  `tcgl_` key, a `tcgo_` token, a missing header or an unknown/unpaired token are the same
  **401** (the firmware wipes its token and re-pairs on it). Everywhere else a `tcgp_`
  bearer is a plain **401**: `resolve_principal` refuses every device kind's label
  (`devices::is_device_token`) before any JWT decode or lookup (so `AuthUser`, `WritableUser`, `SessionUser` and `MaybeUser` all 401 it, flag on
  or off), the MCP auth treats it as an unknown credential, and the per-user limiter never
  resolves it (it is neither a JWT nor a delegated label — no bucket, no lookup; the device
  routes sit outside that limiter anyway). A printer token reaches its own printer's jobs
  and nothing else: every job query filters on the token's `printer_id`, and a foreign or
  unknown job is the generic **404**. A life counter's `tcgd_` token is a 401 on the printer's
  device routes, as `tcgp_` is on the life counter's. The prefix
  (`DeviceKind::Printer.token_prefix()`) must never start with `tcgl_`/`tcgo_`/`tcgc_`/`tcgr_`
  or another kind's (pinned by test).
- **A delegated credential prints; only a session pairs.** Pairing preview/approve, rename
  and unpair are `SessionUser` (an API key or OAuth token is the usual **403**
  `session_required` — a delegated credential never pairs, renames or unpairs a device). The
  printer list, the job list, the print preview and the slip catalog and preview are
  `AuthUser`; printing a card or a slip, the test print, the raw-raster enqueue and cancel are
  `WritableUser` (a read-only key or `read` grant
  is **403** `read_only_credential`). Because those reach delegated credentials, the OAuth
  consent wording covers them — `oauthConsent.ts` `PRINTER_ACCESS`, appended by
  `accessDescriptions(kind, { printers })` only when the consent preview's `printers` field
  (`Config::printers_enabled`, sent with the consent data itself, never read from `/api/config`)
  is true (§ OAuth authorization server). A foreign/unknown printer or job is **404** on every route, checked
  before any rendering.
- **One renderer, on the server.** Every card print — the SPA's dialog, its preview, the REST
  `POST /api/printers/{id}/print`, the MCP `print_card` tool — goes through one core,
  `printers::print::print_card_for` / `render_card_for`, over `printers::render` (the test
  print too, `render::test_print`); the browser composes nothing and only paints the raster
  the server returns (`web/src/lib/printer/raster.ts`). The core holds no DB connection across
  slow work: the ownership check and the card lookup are single queries, the art crops come
  through the image cache's own lazy path, one card at a time
  (`handlers::catalog::card_art_crop` — the image proxy's `fetch_card_image`, never a bulk
  path), and the render runs on the blocking pool under `RENDER_LIMIT` (4 at once). An art crop
  that cannot be fetched or decoded prints text-only there and is counted (`missing_art`),
  never an error. A card too long for one strip steps down once (regular → compact) and is
  then a **422**, never truncated. Symbols print larger than the text they sit in (one ratio,
  `render::text::symbol_size`, the cost included), so a line holding one gets a taller line box
  while plain text keeps its pitch. A finished render is memoised per (game, card id,
  `updated_at`, `RENDER_VERSION`) — only when every art crop was present, so a transient
  failure is retried — so a preview followed by its print renders once; bump
  `render::RENDER_VERSION` with any change that alters the output for the same card. The
  queued raster goes through the same `jobs::enqueue` as a raw upload (cap, TTL, wake).
- **Slips are text-only plans through the same renderer and queue.** A slip — a tabletop
  helper (`monarch`, `initiative`, `day_night` — both sides on one strip — `citys_blessing`,
  `ring`) or a custom token (name, type line, rules text, P/T) — is a `PrintPlan` with no art
  slots (`printers::slips`, pure) rendered by the same `render::render_card` and queued by
  `printers::print::print_slip_for` / `render_slip_for` (`GET /api/printers/slips`,
  `POST /api/printers/slips/preview`, `POST /api/printers/{id}/slips`); no second layout,
  so card output and `RENDER_VERSION` are untouched by slips. The helper wording is fixed in
  `printers::slips` (the official helper cards, checked against the vendored CR) — a wording
  change is a code change, never data. A custom token's fields are cleaned (every whitespace
  character — a tab included — becomes a space first, then control and bidi characters are
  dropped — the newline kept in `text` only as a paragraph break — spaces collapsed, trimmed,
  blank = absent) and bounded (`CUSTOM_*_MAX`: name 1–60, type line ≤ 60, text ≤ 500,
  power/toughness ≤ 4 each with no whitespace inside — judged on the raw trimmed input — both or
  neither) — **422**, never truncated. Two more **422**s keep a slip from printing anything but
  what was typed: a `{…}` in `text` (the name and type line are plain text, never tokenised)
  must have a body of 1–`SYMBOL_BODY_MAX` (5) characters without whitespace — a longer one
  would be one unbreakable label wider than the strip, i.e. clipped — and every character of
  every field must be drawable by the embedded Inter faces (`Fonts::can_print`, after the
  renderer's own look-alike fallbacks; a symbol body by `can_print_symbol`) — Latin and common
  punctuation, never Greek, Cyrillic, CJK, Arabic, emoji or arrows, which would print as boxes.
  Catalog cards are never so checked; the request carries exactly one of `helper` /
  `custom` (both or neither **422**, an unknown helper id **422** naming the valid ids); a slip
  too long for one strip is the render's **422**. Order: the body's shape (slip, then copies)
  → the printer (**404**) → render → queue; a slip job has `card_id: null` and the slip's name
  as its title. No memo (no art, a few ms). The MCP `print_slip` runs
  the same `slip_spec` and `print_slip_for`; its schema's helper enum and field bounds are read
  off `HelperSlip::ALL` and `CUSTOM_*_MAX` (pinned by test).
- **Fonts are embedded and licensed.** `render::fonts` `include_bytes!`es static instances of
  Inter (500/600/700/800, italic 500) and a subset of the Mana symbol font from
  `api/assets/fonts/`, each beside its SIL OFL 1.1 text; a font change rebuilds those files
  (their headers say how) and bumps `RENDER_VERSION`.
- **Pairing is a device code flow; the token is delivered exactly once** (the shared
  `devices::pairing`, kind `printer`; handler cores `handlers::devices::pairing`). The device
  opens a pairing (`/device/pair`: a 256-bit `device_secret` + an 8-character, 40-bit
  `user_code` from `devices::codes::ALPHABET`, both SHA-256 at rest, 10-minute TTL). Preview
  and approve share **one** lookup (`pairing::find_live`, filtered on the kind); unknown,
  expired, already approved, malformed and other-kind codes are one generic **404**.
  Approval (`pairing::approve`) takes the
  password reset's per-user lock (`auth::refresh::lock_user_session_state`) and re-checks
  the session generation under it (the API-key creation pattern), counts the per-kind cap
  (`DeviceKind::Printer.max_per_user()` = 5, the sixth → **422**; other kinds' devices don't
  count) and claims the code by a conditional
  `UPDATE … approved_at IS NULL` in the same transaction, creating the printer row
  token-less and re-arming the pairing's expiry as the device's exchange window. The name
  is validated (1–40 characters after `text::is_stripped_from_display`) **before** the
  code is touched, so a bad name never spends it. `/device/token` answers `pending` until
  then and the token in exactly one response: one transaction spends the pairing
  (`exchanged_at IS NULL`) and stamps the token's hash on the printer
  (`token_hash IS NULL`) — a second poll, an expired pairing or an unpaired printer is the
  generic **401**. The plaintext exists only in that response; a lost response leaves a
  paired printer nobody holds a token for, which the user unpairs (`tradeoffs.md`).
- **Password reset unpairs every device of every kind.** `devices::store::revoke_all_for_user`
  runs in the reset transaction beside the refresh-token, API-key and OAuth-grant sweeps: it
  deletes the account's jobs, its life counters' remembered `change_id`s, its card displays'
  states (`card_display_states`), its devices of every kind (killing their tokens) and every
  pairing it approved — including one approved but not yet collected, so the device's next poll
  is a 401.
  Unpairing one printer (`DELETE /api/printers/{id}`) is the same delete scoped to it; both
  wake a waiting long poll (the sweep returns the removed printer ids, which the reset
  handler wakes once its transaction commits), which re-checks the printer and answers
  **401**. Account
  deletion runs the same sweep (§ Auth).
- **Delivery is at most once; the TTL is enforced where jobs are read.** The claim
  (`jobs::claim_next`) is a conditional `UPDATE … SET status = 'sent' WHERE status =
  'queued' AND created_at > now − JOB_TTL` — oldest first, one winner per job, never
  re-delivered (a device that dies mid-print leaves the job `sent`; the user re-queues).
  A queued job past `JOB_TTL` (10 min) is never delivered whether or not the prune has run
  (the predicate is in the claim, the cancel and the queue-cap count; the list shows it
  `expired`). The raster is readable only by its own printer while the job is `sent` and
  for less than `SENT_RASTER_TTL` (10 min) after the claim — that bound is in the read's own
  predicate (`jobs::sent_raster`), so it holds before the prune drops the bytes — and its
  bytes are set to NULL on every terminal transition (ack, cancel, expiry) and by the prune
  `SENT_RASTER_TTL` after a claim; rows are deleted 24 h after creation. `prune` (in the
  6-hourly maintenance, and every 5 minutes while enabled) only bounds storage.
- **An uploaded raster is validated, never interpreted.** The raw-raster enqueue (an API
  client's own artwork) checks `width == 384`, `1 ≤ height ≤ 1600`, standard base64, and
  `len == 48 × height` exactly (`printers::raster::decode`, all **422**), stores it as a
  BLOB, and streams it back byte for byte — it never decodes it. The enqueue route alone carries a raster-sized body
  (`MAX_PRINT_JOB_REQUEST_BYTES`, 128 KiB, a `const` assert ties it to the tallest raster);
  every other printer route is capped at 4 KiB. ≤ 20 live queued jobs per printer (the
  21st → **422**), counted under a lock on the printer row.
- **The long poll holds no DB connection and is bounded.** `jobs/next?wait=` is clamped to
  25 s; it arms the per-device `Notify` (`devices::signals`, `AppState::device_signals`,
  keyed by device id) **before** each claim
  attempt, then sleeps on it or a 5 s re-check (the re-check is what makes a job queued on
  another instance of a multi-instance deploy arrive), each check its own pooled query. An
  enqueue, unpair or password reset on this instance wakes it at once.
- **Rate limiting.** Four per-IP classes, all failing open like every limiter:
  `IpRoute::PrinterPair` (`/device/pair`, 10/min — a row per call), `PrinterToken`
  (`/device/token`, 120/min), `PrinterDevice` (the job routes, 300/min — a NAT of printers)
  and `PrinterClaim` (`/api/printers/pairing/{preview,approve}`, 30/min) on top of the
  per-user General bucket every user route rides — except the card print
  (`/api/printers/{id}/print`, per-user **Import**: an art fetch plus render CPU, and paper —
  the expensive-write bucket the imports use) and its preview (`/api/printers/preview`,
  **Analytics**: the same render as a memoised read). The slip print
  (`/api/printers/{id}/slips`) is **Import** too (paper comes out); the slip preview
  (`/api/printers/slips/preview`) and catalog stay **General** on purpose — no art fetch, no DB,
  a few ms of CPU already bounded by `RENDER_LIMIT`, and the SPA re-previews as a custom token
  is typed (`UserRoute::from_path` keeps `slips/…` off the `{id}/…` arms, pinned by test). The MCP `print_card` and `print_slip` charge the same
  Import class in-tool (`tools::rate::PRINT`) after its shape checks, before any DB work. Guessing a live code is bounded by the
  40-bit space, the 10-minute TTL and those two limiters (≤ 30 guesses a minute per address,
  ≤ 300 per account). The device routes are in their own `no-store` group outside the
  per-user limiter; a `429` carries `Retry-After`.
- **The MCP printer tools** (`mcp/tools/printers/`, listed only with `PRINTERS_ENABLED`), each
  over the core its REST route runs: the reads `list_printers` (name, model, online, last seen,
  queued jobs; never a token) and `list_print_jobs` (`printers::print::jobs_for` — the route's 50
  newest, never a raster; titles and details are user/device text, described as data), and the
  writes `print_card` (`print_card_for`), `print_slip` (`slips::slip_spec`, then `print_slip_for`;
  exactly one of `helper` / `custom`, `custom` closed by `deny_unknown_fields` because the
  dispatch guard reads top-level keys only), `print_test_page` (`test_print_for`) and
  `cancel_print_job` (`cancel_job_for`; destructive — the queued raster is dropped; only a job
  still queued, the REST `409` otherwise). The writes are in `is_write_tool`, so a read-only
  credential is refused in the dispatch seam and `refuse_undeclared_arguments` refuses a stray key
  or `preview`. They have **no `preview` and no carve-out**: a print cannot be undone (paper comes
  out), so each description ends with a confirmation sentence — what prints (the card; the
  helper, or the custom token's full text), on which printer, how many copies; the job's title and
  printer for a cancel — then the user's explicit confirmation. Shape checks come first, then the
  rate charge (`print_card` / `print_slip`: Import; the rest are General routes and charge
  nothing), then DB work. A foreign and an unknown printer (or job) are one not-found.
  **Never tools**: pairing, renaming and unpairing (session-only), the device protocol, and the
  raw-raster enqueue — a model cannot usefully author bitmap bytes and the user could not confirm
  what they would print.

## Life-counter devices

Pairing a physical **life counter** (a table device with a knob; the reference device is the
Guition JC3636K718C knob display — a round 360 × 360 touch screen, a knob that turns but
doesn't press) to an account, and the protocol it uses to list, start, read and change the
account's life-counter games (`LIFE_DEVICES_ENABLED`, off by default; the shared device seam
`api/src/devices/`, domain `api/src/life_devices/`, handlers `api/src/handlers/life_devices/`
and `api/src/handlers/devices/`; the wire contract in
[`api-contracts.md`](./api-contracts.md#life-counter-devices-api-contract), the why in
[`tradeoffs.md`](./tradeoffs.md#life-counter-devices)). The second paired-device kind.

- **Off means absent.** `Config::life_devices_enabled` gates every `/api/life-devices…` route
  (none registered → 404); `/api/config`'s `life_devices_enabled` is display-only (the SPA's
  pages, its API & apps link and the live game's refresh). Every route is out of OpenAPI
  (`INTENTIONALLY_UNDOCUMENTED`: the session flow and the device protocol). No MCP tool, no
  `AuthUser`/`WritableUser` route — so `oauthConsent.ts` is untouched; a new delegated-credential
  route here would mean revisiting it.
- **One paired-device seam, every query names its kind.** `paired_devices` /
  `device_pairings` (the printer's tables renamed in place by `m…103`, ids kept, a `kind`
  column) are read and written only in `devices/` (`store.rs`, `pairing.rs`, `prune.rs`), and
  every lookup there that resolves or lists a device, pairing or code — by user, token, secret,
  code or id — carries `kind` — a printer list never shows a life counter, a code, device
  secret, token or id of one kind is the generic 404/401 on the other's routes. The deliberate
  exceptions carry no `kind`: the every-kind sweeps (`store::revoke_all_for_user` — a password
  reset unpairs **every** kind — and `prune::run`'s dead-pairing and token-less-device passes)
  and the deletes keyed by a device id `store::unpair` has already kind-checked; never "fix"
  them with a kind filter. A source
  scan (`devices::tests::the_device_tables_are_queried_only_from_this_module`) fails on a
  `PairedDevice::`/`DevicePairing::` query anywhere else (security tests and the migration
  excepted). Each kind has its own token prefix (`DeviceKind::token_prefix`, `tcgp_` / `tcgd_` / `tcge_`,
  pinned distinct and clear of `tcgl_`/`tcgo_`/`tcgc_`/`tcgr_`), its own cap (12 life
  counters or card displays, 5 printers, counted per kind), its own pairing page, its own per-IP classes. A new kind is a
  `DeviceKind` variant and its routes — the shared tables never need a migration, though a kind
  may bring a table of its own (`life_device_changes`, `life_device_proposals`,
  `card_display_states`), which `unpair` and
  `revoke_all_for_user` must then clear — **after** locking the device rows: every
  multi-statement writer takes its row locks as pairings → devices → what hangs off a device (the
  token exchange, a print, a card send, unpair, the sweep), and the opposite order deadlocks on
  Postgres (pinned by `device_unpair_and_sweep_on_pg`). The third is [Card displays](#card-displays).
- **The `tcgd_` token reaches its owner's `mtg` life-counter games — and, where the server can
  print by voice, the prints the assistant proposed to that very device — and nothing else.**
  `life_devices::extractor::LifeCounterDevice` (over `devices::extractor::authenticate`, kind
  `life_counter`) is the four game routes' (and the three voice routes') only credential: a session JWT, a `tcgl_` key, a
  `tcgo_` token, a printer's `tcgp_`, a missing header or an unknown/unpaired token are the same
  **401**. Everywhere else a `tcgd_` bearer is a plain **401** (`devices::is_device_token` in
  `resolve_principal`, flag on or off; MCP and the per-user limiter treat it as an unknown
  credential). The games are read through the life counter's own `load_session` (owner + game
  slug `mtg`, fixed server-side): a foreign, other-game or deleted session is **404**.
- **Session-only management.** List, pairing preview/approve, rename and unpair are
  `SessionUser` (an API key or OAuth token is **403** `session_required`); a foreign/unknown/
  other-kind id is **404**. Pairing is the shared device code flow (see § Thermal printers'
  pairing bullet — same lock, generation re-check, single-use claim, exactly-once token), with
  the life counter's own `verification_url` (`{PUBLIC_SITE_URL}/life-devices/pair?code=…`).
  Unpair and the password reset (`devices::store::revoke_all_for_user`, every kind) drop the
  device's remembered `change_id`s and print proposals with it and wake its waiting poll, which answers **401**.
- **Writes only through the life counter's adjust core.** A device's life change is
  `handlers::tools::life::adjust_life_with` with a `DeviceChangeKey` — the same body as REST's
  and MCP's `adjust_life_for`, so it writes the same `adjust`/`life` history row, under the same
  session lock, finished-game gate, seat check and 5000-event cap; `life` is still written in
  exactly the two places of § Tools: the life counter, and no life table gained a column. The
  device sends a delta (`delta ≠ 0`, `|delta| ≤ 1000`), never an absolute, so changes made
  elsewhere compose. Order: field bounds (`delta`, `change_id`) → game 404 → finished **409**
  → seat 404 → under the lock the `change_id`, the cap, the apply. The device handler maps the
  core's only `Conflict` (its finished gate) to `409 { code: "game_finished" }`; REST's 409 body
  is untouched.
- **Idempotency is a table, atomic with the event.** `life_device_changes` remembers
  `(device_id, change_id)` → `(session_id, player_id, event_id)` for 24 h
  (`life_devices::changes`, unique index, FK-less links, device FK cascading). It is looked up
  and inserted **inside the adjust core's transaction, under the session lock** — a known id on
  the same seat is `duplicate: true` with the original `event_id` and nothing written, on another
  seat or game **422** `change_id_reused`; a row past 24 h is forgotten in the lookup itself
  (deleted on the same transaction) whatever the prune has done. A duplicate is only recognised
  while the game is active (the finished gate runs first).
- **The version is a content digest.** `life_devices::view::DeviceGame` is the contract's shape
  field for field; its `version` is SHA-256 over its own canonical JSON with `version` empty
  (first 16 hex) — no map, no float, struct order — so it moves exactly when something the
  shape shows moves (life, a seat added/removed/renamed/reordered, the game renamed or
  finished), never for commander damage, poison, a deck link or `updated_at`, and is the same on
  every instance. The list path (`from_response`) and the row path (`from_session`) are pinned
  equal. No writer needs to bump anything.
- **The long poll holds no DB connection and is bounded.** `games/{id}?since=&wait=` (≤ 25 s,
  clamped; the shared `devices::long_poll::long_poll`) arms **both** `AppState::life_signals` (keyed by session id) and
  `device_signals` (keyed by device id) **before** each read, re-reads at least every 5 s
  (another instance's change), each read its own pooled query; a changed version answers at
  once, an unpair/reset **401**, a delete **404**. Every life core that changes what the shape
  shows calls `life::notify_changed` **after its commit** — `adjust_life_with`,
  `undo_life_event_for`, `add_player_for`, `update_player_for`, `remove_player_for`,
  `reorder_players_for`, `update_session_for`, `finish_session_for`, `delete_session_for`. A
  missed wake is latency, not a bug (the re-check and the digest), but a new such core should
  join the list.
- **The print assistant proposes; it never prints.** `api/src/print_assistant/` turns what someone
  says to their paired counter ("a random human token", "the zombie my commander makes") into 0–5
  prints for them to confirm on it. There is no print tool and no write tool in its loop, and
  adding one breaks the feature's whole safety argument.
  - *Gate.* On iff `PRINT_ASSISTANT_ENABLED`, resolved once at boot by
    `print_assistant::settings::resolve`: on without any one of `PRINTERS_ENABLED`,
    `LIFE_DEVICES_ENABLED`, `ANTHROPIC_API_KEY`, `PRINT_ASSISTANT_MODEL` and
    `ELEVENLABS_API_KEY`, or with a cap that is not a whole number ≥ 1, **refuses to start**, so
    there is no half-configured state to handle. The model has no default and no model id appears
    anywhere in the repo (a default would go stale silently); tests use a made-up one.
  - *Who.* A paired life counter, on its own voice routes, and nobody else: the web app, an API
    key, an OAuth app and an MCP client have no route to it (pinned by
    `security_tests::print_assistant`). Someone at a browser who wants to print in plain words
    connects an assistant over MCP (`print_card` / `print_slip`). A second door means revisiting
    `oauthConsent.ts` and the spend caps. The cores (`assist_for`, `voice::transcribe_for`) take no
    HTTP types.
  - *Tools.* Exactly `tools::MCP_TOOLS` — a hand-picked list of MCP **read** tools about cards,
    decks and tags, run in-process through the one `mcp::server::dispatch` (so undeclared
    arguments, the deck seal and the tools' own rate classes all hold) — plus four of its own:
    `find_cards` (the listing's filter through `filter_cards`, ≤ 30 rows that carry type line,
    size, colours and short text, so same-named tokens can be told apart; it replaces
    `search_cards` here, in the shared tools' descriptions too, and the shared MCP row is
    untouched), `get_deck_tokens` (a deck's tokens, Analytics class, or one card's for a seat with
    only a commander; `made_by_commander` is judged over every source, before the source lists are
    cut), `pick_random_cards` (the server draws, over distinct cards, never the model) and
    `propose_prints`. The shared ones are pinned by test to be reads that exist. Nothing about the
    collection, sharing, alerts or the account. A name off the list is an error result, never
    dispatched. It works with `MCP_ENABLED` off and changes nothing at `/api/mcp`.
  - *Proposals are checked, not trusted.* Every `propose_prints` item is resolved to a real card
    or a slip the renderer can print; one bad item sends the whole call back to the model as an
    error it can correct. `refusal` and `max_tokens` replies are never acted on, even with a
    whole-looking tool call in them.
  - *Bounds.* 6 turns, 8 tool calls a turn, 24 KiB a tool result, 96 KiB of them a conversation
    (every turn re-sends them all, so this is what keeps one counted request near one request's
    price; past it lookups answer an error and only `propose_prints` runs), 45 s in all, 8
    conversations at once per process and one per account (a drop guard, taken before the spend
    charge). A clip is raw 16 kHz mono PCM, ≤ 512 KiB, so its bytes bound its length (16 s). The
    key terms' deck reads charge the Analytics class; with none left the clip is transcribed with
    fewer terms. The life session is read through `load_session` (foreign = **404**); its names,
    like the request, reach the model inside one delimited block they cannot close.
  - *Spend caps fail closed.* `ratelimit/spend.rs` (per user a minute and a day, and per
    deployment a day; shared through Redis when it is configured) is charged after the shape
    checks and **before** any model or speech work. It is not `RATE_LIMIT_ENABLED`'s: turning rate
    limiting off does not turn these off, and a Redis that is configured but can't answer is a
    **503**, never a free pass. Voice has its own pool. A refused charge spends nothing; a failed
    upstream call is not refunded.
  - *Privacy.* Never logged, at any level by our code: the request, the audio, the transcript, the
    keys, an upstream error's body (status and request id only; the client gets one fixed `503`).
    No DB connection is held while Claude or ElevenLabs is awaited. The speech client follows no
    redirects, so the key and the clip go to one host.
- **A spoken print** (`life_devices/{voice,proposals}.rs`, handlers `life_devices/voice.rs`):
  a clip into words, the words into prints to confirm, one confirmed print onto a printer.
  - *Gate.* `Config::life_voice_print_enabled` — the print assistant is on, which needs all the
    rest; without it the three routes are not registered (404). The games list's top-level `voice_print` tells the device. It is **never** a `DeviceGame` field:
    that would move every game's `version`.
  - *The token prints only what was proposed to it.* It names a proposal, never a card or a
    slip: `assist` remembers each proposal in `life_device_proposals` under an unguessable id
    for **that device**, for 10 minutes, judged on read. An unknown id, another device's (the
    same owner's too) and an expired one are one **404** `proposal_expired`; the printer is
    checked as the owner's (a foreign one a plain **404**). A route that let the token name what
    to print would hand every paired counter the printers.
  - *At most once, and never lost.* The render runs first, outside any transaction. Then
    `proposals::print_once` takes the printer's row lock, then the proposal's, and inserts the
    job (`printers::jobs::insert_locked`, the queue cap included) and stamps `job_id` in **one
    transaction**. A repeat or a racing confirmation answers `duplicate: true` with the first
    job's id whatever printer or copies it names; any failure leaves the proposal to be tried
    again. A **commit** that fails may have happened all the same, so `settle` reads the row back
    under its lock (which the lost transaction holds until it is over; a plain read of an
    unstamped row proves nothing): stamped is that job's `200`, unstamped a definite failure, and
    what can't be settled in 5 s is **503** `print_unknown`, never a plain 500. An error speaks for
    its own attempt only: after a lost answer only a `200` settles it. A printed proposal is recognised before the copies, the rate class and the printer
    are looked at, and past the 10 minutes, until the prune takes it with its job's day
    (`PRINTED_PROPOSAL_RETENTION`): a late retry must not be told nothing was queued.
  - *Budgets are the account's.* One set of spend caps and one running request per account,
    whichever of its counters asks. The device routes sit outside the per-user limiter, so the
    print charges the **Import** class itself, as every print route does. An account with no
    printer is **409** `no_printer` before anything is charged or sent, so the game
    (`load_session`, **404**) and the printers are read before the spend charge.
  - *Kept.* A row holds a card id, or the slip the assistant wrote; never the clip or the words
    spoken, which are not logged either. Unpair, a password reset, the device prune and account
    deletion remove rows. No DB connection is held across speech, the model, the art fetch or
    the render.
  - *Said when pairing.* With it on, `/life-devices/pair` and `/life-devices` say what a counter
    may send and print (`useLifeVoicePrintEnabled`, off `/api/config`'s display-only
    `life_voice_print_enabled`). Keep the wording in step with the token's
    reach.
- **Rate limiting.** Five per-IP classes (failing open): `LifeDevicePair` (`/device/pair`,
  10/min), `LifeDeviceToken` (`/device/token`, 120/min), `LifeDevice` (the four game routes,
  600/min), `LifeDeviceVoice` (the three voice routes, 30/min, matched before `LifeDevice`) and `LifeDeviceClaim` (`/api/life-devices/pairing/{preview,approve}`, 30/min) on top
  of the per-user General bucket the session routes ride. The device routes are their own
  `no-store` group outside the per-user limiter; a `429` carries `Retry-After`. Bodies ≤ 4 KiB, but for a spoken
  request's clip (512 KiB) and its words (8 KiB).
- **The SPA** (`/life-devices`, `/life-devices/pair`, a `ROUTES` row each) pairs and manages
  through `lib/api/lifeDevices.ts` (pairing calls from the shared `lib/api/devicePairing.ts`,
  the engine `useDevicePairing`, the page body `components/devices/DevicePairPanel.vue` — both
  shared with the printer). With the flag on, the open live game re-reads itself every 5 s
  (`lib/lifeLiveRefresh.ts`): only while active, visible, and with no tap pending or committing,
  and each tap commit cancels a read in flight first — so a background read never lands after
  a commit's authoritative answer.

## Card displays

Pairing an e-paper **card display** (the reference hardware is the Xteink X3 / X4 / X4 Pro
e-readers) to an account and showing it the card the user last sent (`CARD_DISPLAYS_ENABLED`, off
by default; the shared device seam `api/src/devices/`, domain `api/src/card_displays/`, handlers
`api/src/handlers/card_displays/`; the wire contract in
[`api-contracts.md`](./api-contracts.md#card-displays-api-contract), the why in
[`tradeoffs.md`](./tradeoffs.md#card-displays)). The third paired-device kind: the seam's rules
(every query names its kind, codes/secrets/tokens/ids never cross kinds) are in
[Life-counter devices](#life-counter-devices) and hold here unchanged.

- **Off means absent.** `Config::card_displays_enabled` gates every `/api/card-displays…` route
  (none registered → 404); `/api/config`'s `card_displays_enabled` is display-only. Every route
  is out of OpenAPI (`INTENTIONALLY_UNDOCUMENTED`: the session flow and the device protocol).
- **Session-only, sending included (v1).** List, pairing, rename, unpair, send, clear and preview
  are all `SessionUser` (an API key or OAuth token is **403** `session_required`), and there is no
  MCP tool — so `oauthConsent.ts` is untouched. Opening any of them to a delegated credential, or
  adding a tool, means revisiting the consent wording. A foreign/unknown/other-kind id is **404**
  before the card is looked at.
- **The `tcge_` token reaches its own display's current card and nothing else.**
  `card_displays::extractor::CardDisplayDevice` (over `devices::extractor::authenticate`, kind
  `card_display`) is the three frame routes' only credential: every other credential, another
  kind's token included, is the same **401** there, and a `tcge_` bearer is a plain **401**
  everywhere else (`devices::is_device_token`, flag on or off).
- **Latest wins; the intent is stored, never pixels.** `card_display_states` holds one row per
  display (PK `device_id`, device FK cascading; created lazily by the first state poll or send):
  the current card as `(game, external card id, face, sent_at)` or all NULL, a `revision`, the
  panel the device last described, and its last report. A send replaces, a clear removes, nothing
  expires or is claimed. Never add a queue, a history or a stored raster here. The row is read and
  written only through `card_displays::states` (plus `devices::store`'s unpair and password-reset
  deletes); the device's columns (panel, battery, shown) and the owner's (card, revision) are
  separate column-wise `UPDATE`s, so neither overwrites the other. A send always bumps the
  revision; clearing an empty display writes nothing.
- **The version is a digest, computed in one place.** `card_displays::version::version_of` over
  (device id, revision, game, card id, face, width, height, bits, rotation, `RENDER_VERSION`),
  first 16 hex of the SHA-256; "nothing to show" has one too. `/state`, the raster read, the ack
  and `CardDisplayInfo.current` all derive it from the stored row. The raster route serves **only**
  the current version (else 404), and an ack is recorded only for it (else 204, dropped; the
  revision is in the `UPDATE`'s predicate). The catalog image's own version is not an input: a
  re-published image redraws nothing by itself.
- **The device describes its panel; the server renders exactly that.** `panel::Panel::new` is the
  one validation (sides 64–1600, ≤ 1,000,000 pixels, 1 or 2 bits, a quarter-turn rotation; 422),
  re-applied when a stored panel is read. The raster is composed upright, then turned
  **clockwise** by `rotation` into the native scan order (pinned by an asymmetric test image at
  all four), packed MSB-first with values as darkness and zero-padded rows. That layout is a wire
  contract with shipped firmware.
- **One core renders, on the server's shared seams.** `card_displays::raster::raster_for` backs
  the device's raster read and the user's preview, so the page shows the display's exact bytes.
  The image comes through the lazy image cache (`handlers::catalog::card_face_image` /
  `fetch_card_face_image`, over the image proxy's `resolve_card_source` — allow-list included;
  never a bulk path, never a second fetcher), is decoded and resampled by the print's `ArtImage`,
  and rendered on the print's blocking pool and process-wide `RENDER_LIMIT`
  (`printers::print::on_render_pool`), with no DB connection held across the fetch or the render.
  The memo (64 rasters, cleared when full) is keyed on the versioned image URL, the panel and
  `RENDER_VERSION`, and keeps only finished renders of the image that URL names: when the image
  cache falls back to an older stored copy (`CachedImage::stale`, a failed refresh) the render is
  served but not kept, or it would outlive the cache's own recovery. A change to the rendered output bumps
  `card_displays::render::RENDER_VERSION` (its own constant, not the printer's), which makes every
  display redraw. The tone and resampling shared with the print live in
  `printers::render::{art,dither}`: a change there that moves pixels bumps **both** versions.
- **No image is refused at the send; a failed fetch is "not now".** A card (or face) without an
  image is **422** `no_image` — never a text stand-in. On the raster route anything that keeps a
  *current* card from being drawn (the fetch, the decode, a card the catalog has since dropped) is
  **503**, never 404: a 404 means "not the current version", and would send the device straight
  back to `/state` for the same one. The render memo keeps nothing of a failure, but the image
  cache's negative cache does: a transient failure is retried on the next request, a definitive
  provider 4xx is answered from memory for up to 6 h (`images::NEGATIVE_TTL`, per process).
- **The long poll is the shared one.** `state?wait=` (≤ 25 s, clamped) runs
  `devices::long_poll::long_poll` like the printer's and the life counter's: the device's
  `device_signals` handle armed **before** each look, a look at least every 5 s, no DB connection
  held, **401** once the device is gone. Send, clear, unpair, the password reset and an account
  deletion wake it, after their commit.
- **Rate limiting.** Four per-IP classes (failing open): `CardDisplayPair` (10/min),
  `CardDisplayToken` (120/min), `CardDisplayDevice` (the three frame routes, 300/min) and
  `CardDisplayClaim` (pairing preview/approve, 30/min) on top of the per-user bucket. The raster
  preview is per-user **Analytics** (it renders); everything else, the send included, General.
  The device routes are their own `no-store` group outside the per-user limiter. Bodies ≤ 4 KiB.

## Tools: the life counter

- **Tools** (`/api/tools/{game}/...`) is a *namespace*, not a surface: play aids backed by the
  caller's own rows, grouped so a second tool adds a path segment rather than a new top-level
  route family (the API mirror of the SPA's `/tools` section, placed the way `/keywords` is).
  Today it holds the **life counter** — a container surface like decks (`life_sessions` /
  `life_session_players` / `life_events`), not a holdings twin, so it rides no `makeHoldingApi`.
  A seat and an event have **no `user_id`** (they hang off `session_id`), so every seat/event
  route must `load_session` first — a foreign id is **404, not 403**. Four invariants:
  **(1) a finished session is immutable** — every life/seat/undo write gates on
  `require_active` and answers **409**, because a recorded result already counts towards the
  per-deck record; start a rematch (`from_session_id`) instead. **(2) `life` is written in
  exactly two places** — a tap appends one event and moves the seat by its delta, and an undo
  re-folds the seat's whole chain through the pure `life/replay.rs` fold (which is why the fold
  honours `set` as an absolute and `adjust` as relative, and clamps rather than overflowing);
  nothing else may write it — and that survived the arrival of a **second counter axis** (#595)
  precisely because the other counters got **no column**. **(3) a seat names what was played in one of two mutually exclusive
  ways** — `deck_id` (one of *yours*, which is what builds a record) or `commander_card_id` (for the
  opponents whose deck you'll never have); both at once is a **422**, because a deck already knows
  its commander and the pair would surface as a wrong record rather than an error. **(4) both links
  are FK-less and orphan-tolerant** (the call `price_alerts.card_id` makes) — deleting a played deck,
  or a re-import dropping a card row, must neither fail nor delete history, so reads report the link
  absent and `life/stats.rs` inner-joins `decks` *scoped to the caller*. A **rematch** distinguishes
  a *copied* reference (dropped once it stops resolving, so an old pod stays re-playable) from an
  *explicit* one (still a `404`).
  **A seat's league link** (`life_session_players.league_player_id`, not on `LifeSeatResponse`)
  belongs to [leagues](#tools-leagues): written only by the leagues module (the finished-game
  carve-out — attaching a finished game writes that metadata, never life or a result — is
  there), never by a seat route, and never copied by a rematch; `LifeSessionDetail.league`
  (filled by `session_detail`, so on the read and every detail-returning write) is its link
  back.
  **Counters beyond life** (#595 — poison/energy/experience, plus commander damage keyed by the
  *source* seat) ride `life_events.counter` + `source_player_id` rather than five more seat columns,
  so invariant 2 holds unchanged: they're folded out of the history by `replay_seat` (one chain per
  `(counter, source)`, each from its own start — `starting_life` for life, `0` for the rest — and
  within its own bounds, where only `life` may go negative), and a commander-damage tap deliberately
  does **not** move the target's life (the player reconciles it, as at a real table). Damage is per
  commander, so 7 from one and 6 from another is never 13 from either — that's what the 21 threshold
  is measured against. The source link is FK-less and orphan-tolerant like invariant 4's pair: a seat
  that leaves cascades away with *its own* events but not with the damage it dealt. Which counters a
  game tracks is `life_sessions.counters` (CSV, defaulted from `format`, `life` implicit and never
  listed); writing an untracked one is a **422**, switching one off keeps its recorded values (the
  SPA shows any counter still holding one), and a lethal threshold (21 damage, 10 poison) only ever
  *suggests* a result — a session must never finish itself, since a recorded result is immutable.
  The `layout` slug vocabulary + the per-count layout and per-seat rotation defaults are
  **mirrored** in `web/src/lib/lifeLayout.ts` with tests pinning both sides — as is the counter
  vocabulary in `web/src/lib/lifeCounters.ts`; a slug added on one
  side only is either rejected by the API or renders as something other than its name. The SPA
  batches taps into **one** committed change per run (`composables/useLifeTaps.ts`, keyed by the
  same `(seat, counter, source)` chain the server folds, so a 7-point commander hit is one row) and
  deliberately does **not** retry a failed commit — a request that failed in transit may still
  have applied, so re-sending could double the loss.
  **The MCP life tools** (`api/src/mcp/tools/life/`, see [MCP server](#mcp-server)) ride the
  same cores the REST handlers call (`list_sessions_for`, `get_session_for`,
  `deck_records_for`, `create_session_for`, `adjust_life_for`, `undo_life_event_for`,
  `finish_session_for`, and for managing a game `update_session_for`, `delete_session_for`,
  `add_player_for`, `update_player_for`, `remove_player_for`, `reorder_players_for`), so the
  four invariants above hold there unchanged — a foreign game is not-found, a finished one
  refuses every seat change (a header edit and a delete still work on it, as on REST), `life`
  is written only by those two cores, and a seat is a deck xor a commander. No MCP tool takes a
  layout or a rotation: `update_life_player` patches over the seat `PUT`'s full replace and
  always resends the stored rotation. Extend a core, never a tool, when the rules change.
  **A paired life-counter device** ([Life-counter devices](#life-counter-devices)) is the third
  caller of the adjust core — `adjust_life_with`, `adjust_life_for`'s body with an optional
  device `change_id` remembered on the same transaction — and every core above that changes
  what a device shows wakes its waiting poll after the commit (`life::notify_changed`).
  **Play stats** (`life/play_stats/`, `GET …/life/stats`) keep two scopes apart: *games you
  tracked* (every finished session, no seat attribution) and *seats playing your decks* — exactly
  the per-deck record's seat set (finished, a result, a `deck_id` ownership-scoped to the caller's
  decks for the game), pinned by test to sum to `deck_records_for`. There is no "this seat is me"
  marker, so nothing may widen that set; a lent deck's second seat counts, flagged as
  `shared_table_games`. Events are aggregated in grouped SQL (`SUM(delta)` per chain equals the fold,
  since every stored delta is the real movement), never loaded per row; a knockout's source comes
  from commander damage only (21 from one source, `counters::COMMANDER_DAMAGE_LETHAL`), and an
  orphaned source is "unknown", never an error. Analytics rate class.
  **The event aggregate is an index-only read** (`play_stats/chains.rs`) of
  `idx_life_events_session_counter_chain` (`m…100`: `session_id, counter, player_id,
  source_player_id, delta`) on both backends — a new column it selects joins the index or the
  read goes back to the heap. Its `GROUP BY` is per dialect: SQLite groups in the index's order
  (`session_id, counter, player_id, source_player_id`, so it aggregates as it walks, no
  `TEMP B-TREE` — pinned by `chain_tests`), Postgres by chain (`player_id, source_player_id,
  counter`, a hash aggregate over a nested-loop index-only scan). The two are the same
  partition only because **an event's `session_id` is always its seat's session**
  (`adjust_life_for` inserts only for a seat `load_seat_on` found in that session, the undo
  rewrites `delta`/`life_after` only, a seat never changes session) — a new `life_events`
  writer must keep that; `chains::merge` folds same-chain rows in Rust regardless, and both
  groupings are pinned to a brute-force fold on SQLite and on Postgres
  (`life_play_stats_chain_aggregate_on_pg`).

## Tools: leagues

- **A league is a single-owner container over the life counter** (`/api/tools/{game}/leagues`,
  `api/src/handlers/tools/leagues/`; tables `leagues` / `league_players` / `league_matches` /
  `league_match_players`). A roster member and a match have **no `user_id`**, so every nested
  route calls `load_league` first — a write `begin_league_write` (below) — then `load_member` /
  `load_match` scoped to that league: an unknown, foreign, or other-league league / member /
  match id is a **404, never 403** — on every route. A member id in a manual match's `player_ids` that isn't on this roster is a
  **422** (the league itself was found; the body is wrong). Reads take `AuthUser`, writes
  `WritableUser`, all in the router's `private` group (no-store, the General per-user class).
- **Standings and per-deck records are match-driven and derived, never stored.** The one fold
  (`load.rs` `LeagueData::outcomes` → the pure `standings.rs`) reads the league's matches →
  their linked life sessions that still exist, are the owner's and are **finished** → the
  seats whose `league_player_id` names a member of this roster → the seat `result`
  (`win`/`loss`/`draw`; `none` is not a game). A guest seat (no link) and a link to someone off
  the roster count for nothing. Points = wins·win + draws·draw + losses·loss + **byes·win**; a
  bye is never a game played. `win_rate` is **`null` with no games played, never `0`** (the
  life counter's convention). Rank = points, wins, win rate (null lowest), then roster position;
  level members share a rank (1, 1, 3). A deck record groups by (member, what the seat played):
  its `deck_id` if it still resolves in the owner's decks, else its commander if the catalog
  still holds it, else **unknown** — a deleted deck falls into unknown, never a dangling id. Any
  new result source must flow through this fold, not a stored tally.
- **A match's state is derived from its link, never stored:** one player = `bye`; else no
  `session_id`, or one whose session **no longer exists** = `pending` (orphan-tolerant: deleting
  the life game returns the match to pending and takes its result out of the standings, and the
  match can be started afresh); else the session's `active` / `finished`. `league_matches.session_id`
  is FK-less and **unique** (a game counts towards at most one match, of any league — NULLs
  allowed on both backends); a game with fewer than two seats can't be attached (it would read
  as a bye).
- **`life_session_players.league_player_id` is written only by the leagues module**: at
  `start` (the new game's seats, through the life counter's own `insert_session_on` core via
  `ResolvedSeat.league_player_id`, which `LifeSeatInput` deliberately cannot carry) and at
  `attach` (an existing game's seats). Attaching is the **one deliberate write to a finished
  session's seats** — metadata only, never `life` or `result`, and done with a plain
  `update_many` rather than a life-seat core (those refuse a finished game, which is right for
  them). The life-seat routes never set it, a mid-game added seat is a guest (`None`), and a
  rematch (`from_session_id`) never copies it — so a rematch is never a league game. It is
  not on `LifeSeatResponse`.
- **A league never deletes a life session.** Deleting a match clears its game's seat links in
  the same transaction and keeps the game; deleting a league clears every link to its
  roster (`league_player_id IN` the members) and cascades its own rows. The life side needs
  no change on delete (orphan tolerance). Every `LifeSessionDetail` — the detail read and each
  write's echo, all built by `life::session_detail` (the MCP life tools' projection carries it
  as `league`, absent when null) —
  carries `league` (the match's league id/name, match id, round, table, or `null`) from one
  indexed lookup on the unique `session_id` (`leagues::league_ref_for_session`), so a client's
  cached detail stays coherent.
- **Starting a match** (pending, non-bye only — else **409**) opens the game and links it in
  **one transaction**, the link a compare-and-set on the `session_id` it read (a concurrent
  double start is a 409, never two games); it respects the life session cap; the seats are the
  paired members in order with their default deck/commander only if it still resolves.
- **Every league write locks the league row first, then decides.** Each write core (roster
  add / edit / remove, draw a round, pair by hand, attach, start, delete a match, the header
  `PATCH` incl. finish / reopen, delete the league) opens with `begin_league_write`
  (`leagues/mod.rs`): the transaction's **first statement** is the owner-scoped bump of
  `leagues.updated_at` (an unknown / foreign league updates nothing → 404), and only then does
  it load the league, `LeagueData`, members, matches, deck/commander refs and the life session
  **through that transaction** and run every gate (finished → 409, the latest round unfinished
  → 409, `round = latest + 1`, the next table number, the roster / match caps, "member is in a
  match" → 409, name clashes). Write-first is the codebase's idiom (`touch_deck` first): on
  Postgres the `UPDATE` takes the row lock and the waiter reads the committed rows; on SQLite
  the deferred transaction holds the write lock before any read, so it can't
  `SQLITE_BUSY_SNAPSHOT`. Never read a gate on `state.db` before the transaction (two requests
  both pass it: a duplicate round, a member removed while a pairing seats them) and never touch
  `state.db` inside it (the SQLite pool is one connection). The echo is built from the league
  read inside the transaction, so its `updated_at` is the stored one. The one cross-league race
  — the same game attached into two leagues at once — is decided by the unique `session_id`
  index and mapped to the same **409** (`matches.rs` `match_insert_error`). Creating a league
  has no row to lock: its 200-per-game cap is a read before the insert (a soft bound). Pinned by
  `security_tests::leagues::concurrent_round_draws_draw_exactly_one_round` (a multi-connection
  file-backed SQLite pool).
- **Pairing is drawn by the server** (`pairing.rs`, pure, the RNG injected — production uses
  `play::rng::PlayRng::from_entropy`, the online table's fair shuffle; never client-supplied or
  seeded). `swiss` = shuffle then a stable sort by points; `random` = the shuffle. Pod size 2: a
  bye first for an odd count (lowest-ordered without one, else lowest), then the rematch-free
  pairing nearest the walk order (a bounded search) or, failing that, the greedy walk. Pod size
  ≥ 3: no byes; `pod_sizes` (ceil, or floor when ceil leaves a pod two short; never a pod above
  the life counter's 12 seats). Dropped members are skipped. A new round waits for the latest
  to have no `pending`/`active` match (**409**).
- **A finished league is frozen for roster / round / match writes (409)**; header edits — and
  `PATCH status: "active"`, which reopens it — and every read still work. Removing a member who
  is in any match (a bye included) is a **409** — drop them instead. Bounds: 200 leagues per
  (user, game), 64 members, 100 rounds, 1000 matches, pod size 2–12, points 0–100 → **422**.
  Roster names are unique per league case-insensitively via the stored `name_key` (lowercased,
  trimmed) and a unique `(league_id, name_key)` index — a clash is a **409**, a repeat inside one
  create request a **422**; `attach` maps seats to members by that same key and adds unmatched
  names as members.
- **The SPA keeps the two caches coupled both ways** (`web/src/composables/useLeagues.ts`,
  `useLifeCounter.ts`). Standings are derived from life games, so a life write that changes a
  game's result or existence — finishing a league game, deleting any game — must call
  `invalidateLeagues` (the `['leagues', game]` family); and a league write that creates, links
  or unlinks a life game (start, attach, delete a match, delete the league) must refresh the
  life-session queries, whose `league` ref it changed. A new life write that can change a result
  (or a new league write that links a game) joins the matching side. League keys start with
  `league`, which `useAuthCacheReset` treats as per-user.
- **The MCP league tools ride the same cores** (`api/src/mcp/tools/leagues/`, see
  [MCP server](#mcp-server)): `list_leagues` / `get_league` and ten writes over the `*_for`
  cores above — `add_league_match` is `create_match_for` (`player_ids`) or `attach_match_for`
  (`game_id`), exactly one; `start_league_match` answers the new life game in the life tools'
  shape, which then record and finish it. So every rule here holds there unchanged (the league
  row locked first, the one not-found, the finished league's 409, derived standings, no life
  session ever deleted). They are write-scoped in the dispatch seam, each write ends with its
  confirmation sentence (no carve-out, no preview), the OAuth consent wording names leagues, a
  default deck is a `deck_id` the deck seal reads, and the answers are bounded (latest rounds,
  100 tables, 100 deck records). A life write that changes a result needs no league-side step
  over MCP — the standings are derived on every read. Extend a core, never a tool.

## Tools: the online table (play)

- **The engine is pure, and the only writer of a `RoomState`.** `api/src/play/` knows nothing
  of axum, SeaORM or the socket (that is `handlers/tools/play/`), which is what makes every
  rule testable against a `RoomState` literal. Three functions mutate the table —
  `engine::apply` (one seat's `Action`), `engine::start_game` (lobby → playing) and
  `engine::set_connected` (presence) — and each of them, on success, bumps `state.version` by
  **exactly one**, appends **at most one** log line (`SetPosition` appends none; a dragged
  card must not narrate itself 40 times — nor does a `ToggleFace` of a card the table can't
  read, a private read whose every line would say the hidden card is double-faced) and reports what it touched in `Changes`. That
  one-version-one-step rule *is* the socket's ordering contract, so nothing may write
  `version`, `log` or a zone list from outside. `Changes::log_from` is computed **after** the
  `MAX_LOG` (300) trim, by `log::settle_log`, so `state.log[log_from..]` is exactly the
  entries this call added however many fell off the front. A refused action leaves the state
  untouched — every arm validates before it mutates — so an `ActionError` is never half an
  action. A new action goes in the arm's own module (`engine::moves` zones + the two library
  reads, `engine::cards` permanents + tokens, `engine::hand` hand reveals/shows, `engine::players` life/turn/dice/chat/endings, `engine::random` the at-random picks,
  `engine::batch` the many-card twins) over
  the shared lookups in `engine::table`; the ownership check `controlled` and the holder rule
  `holder_of` have exactly one definition each and keep it. A battlefield arrival **without
  a position** is placed by the one auto-layout, `engine::layout::auto_slot` — four rows by
  type (creatures at the top, then enchantments / planeswalkers / battles / the rest, then
  artifacts, lands nearest the hand), seven slots a row a tapped card's width apart, the first
  slot nothing of that seat's sits on, a few bounded overflow layers that never stack two
  cards — inside the action, so it is atomic with the move and every client
  (the SPA's "Play" and menu "Take control", an assistant over MCP) gets the same layout. A position given is honoured
  exactly; `clone_card` of the actor's own permanent (beside the original) and `set_position`
  (a drag) never auto-place — a copy of anything else, and `give_control`, always do.
- **Hidden information is filtered in `view.rs` only, and the log never leaks what the view
  hid.** The persisted state and the engine hold everything in the clear; the socket layer
  never sends a `RoomState`, only a `Snapshot`/`Patch`/`Peek` built by `view::snapshot_for` /
  `view::patch_for` / `view::card_view` — **per connection**, never computed once and
  broadcast (`registry::apply_action` is the one choke point, and it loops the connections
  inside the state lock). The rules: a **library is a count to everyone, its owner included**
  (`card_view` answers `None` for `Zone::Library` — the order is the secret, and a `look_top`
  / `search_library` answer is a one-off private `Peek` to the *asking socket*, not a change
  in visibility) — **except its shown top**: `view::shown_top(seat)`, the one definition (the
  engine uses it too), is the longest prefix of the library whose ids are all in the one-shot
  `SeatState::revealed_top` (`reveal_top`), extended to the top card while the standing
  `keeps_top_revealed` holds (`keep_top_revealed`), and those cards — and **no other library
  card, whatever `revealed_top` holds** — go to **every** viewer alike (owner, other seats,
  spectators) as whole `CardView`s with `zone: library`, `revealed: true`, listed top first in
  `SeatSnapshot::library_top`; `snapshot_for` / `patch_for` compute the shown set once per call
  (`view::shown_library_cards`) and thread it (`card_view_with`). The shown set is an input of
  the **one** visibility predicate, `view::sees_def(card, viewer, shown)` — a library card is
  readable iff it is in `shown` — so the view and `clone_card` (which builds the same set) can
  never disagree about a shown top; `card_view` (no set: every library card `None`) is
  test-only. Because it is derived, it is kept honest in
  `engine::apply`: every seat's `shown_top` is captured before the action and after it, every
  card in the symmetric difference goes into `Changes::cards` (and its seat into
  `Changes::seats`), so each viewer's patch sends a newly shown card and puts one no longer
  shown in `removed`; and after every successful action `revealed_top` is normalised to the
  prefix it still forms — the safety net for an action that forgot to clear it. A shown top's
  `revealed: true` is a **view** flag (`card_view_with` sets it on a `zone: library` card; the
  `CardInstance::revealed` field is only ever set on a hand card), so a revealed hand card and a
  revealed library top are told apart by `zone`, and neither `reveal_hand` nor `reveal_top`
  touches the other; a **hand** is ids for its own seat and a count (`hand_count`) plus, for
  everyone else, the cards that viewer may see — `sees_def` again: a hand card is visible to
  its owner, to everyone when `revealed`, and to exactly the seats in its `shown_to` (never a
  spectator), granted only by the owner through `show_hand`, per card, never extended to a
  later draw, and cleared together with `revealed` (`engine::table::conceal`, the one helper
  every path out of a hand calls — `moves::relocate` for every move to any zone, the sideboard
  included, a mulligan before its re-mint — and that `concede` calls on every card of the
  conceding seat's hand, which stays in the hand but hidden again — an out seat can't act to
  stop a reveal; same action, one version, the log line unchanged — a card that was revealed
  reaching every other viewer's `removed`, one only shown privately only the `removed` of the
  seats it was shown to) the moment the card leaves the hand; a card's `shown_to` reaches its
  owner whole and anyone else filtered to their own seat (`[me]` or `[]`), so nobody learns who
  else saw it, and a private show is listed per card in `Changes::private_to` (every card a
  `show_hand` changes under its one seat; a concede's shown-only cards under the seats they
  were shown to): `patch_for` sends such a card to a viewer who can see it, puts an unseen one
  in `removed` only for the seats listed (they were just unshown it), and tells every other
  viewer **nothing** — not even the id, which a viewer who once saw the card in a public zone could
  recognise (ids are stable outside the one re-mint mechanism — a randomisation or the
  face-down boundary; a privately shown hand card going face down sends its old id to its
  owner and the seats it was shown to only, `Changes::private_to` under the old id widening
  `Remint::held_by`; a mulligan's old hand goes to every viewer alike, shown or not —
  `docs/tradeoffs.md`); seeing a hand card grants nothing else —
  `clone_card` refuses a hand card the actor can read as `wrong_zone`, and every other
  card-addressed action needs the actor to control it; `reveal_hand` / `show_hand` are each one
  action (one version, one log line) however big the hand; a **sideboard** (`Zone::Sideboard`,
  `SeatState.sideboard` — the cards a seat brought from outside the game) is ids for its own
  seat and only a count (`sideboard_count`) for everyone else, spectators and an assistant seat
  included — never revealed, so `card_view_with` answers `None` for any viewer but the owner
  (a shown library top never makes a sideboard card visible: `shown` only ever matches a
  `Zone::Library` card), and an
  action naming another seat's sideboard card answers `NoSuchCard` **before** any zone or
  ownership answer — exactly a made-up id, no existence oracle; `CardDef.is_sideboard` is load-time only — `start_game`
  reads it off `SeatState.deck` and clears it on the seated instance, so no table card ever
  says it came from a sideboard (a revealed or played one has a main-deck copy's def); a **face-down battlefield card** is a `CardView`
  with `def: None` for everyone but its controller — an id with no identity, which is why
  `CardId`s are random `u32`s minted per room by `rng::card_id` and **never catalog ids**; a
  **CardId is re-minted whenever the engine randomises a library's order** —
  `engine::library::remint`, the one helper: `shuffle` and `mulligan` over the whole library
  (a mulligan's merged library **before** the new hand is drawn, so the redrawn hand is fresh
  too), `bottom_random` over the cards it moves; it re-keys `state.cards`, sets `card.id`,
  replaces the id in the library in place, drops the old one from `peeked` / `revealed_top`,
  and records an `engine::Remint { old, new, held_by }` in `Changes::reminted` — **the one
  re-mint mechanism** (the face-down re-mints below ride the same record) — whose old id
  `view::patch_for` sends in `removed` only to the viewers `held_by` names: `Everyone` if a
  client may hold it (it was in the seat's shown top before the action, or the action already
  put it in `Changes::cards` — a mulligan's old hand), `Nobody` otherwise, since no client
  holds any other library card; a new id is never in `removed`. Ids are otherwise stable, and a library id is not always secret (a shown top went to everyone whole, a public
  card put into the library keeps the id the table knew it by): kept through a randomisation,
  it would let the table follow the card — a later draw's `removed` would say "that one was
  drawn", a face-down permanent would keep it. A new action that randomises an order must
  call `remint` (`library_tests.rs` pins it from every viewer's side, patched client model ==
  fresh snapshot); a **spectator** (`viewer == None`) sees exactly what "everyone else" sees.
  A **face-down card in exile** (`move_card` / `move_library_card` with `zone: exile,
  face_down: true`, `move_from_library` face down into exile, or `set_face_down` on a face-up
  exiled card by its owner — the graveyard, hand, library, command zone and sideboard have no
  face-down state, `face_down` there is ignored; the one decision is
  `moves::going_face_down`) is seen whole by exactly one seat, its
  `CardInstance::visible_to` (the actor of a move that showed it the card; `None` = nobody —
  always so after `move_from_library`, "exile the top card face down without looking", where
  nobody, the actor included, saw it), and by nobody else — **its owner included** when it is
  not that seat. That rule lives **inside `view::sees_def`** (`viewer == visible_to`, never a
  spectator), so `card_view_with` and `clone_card` follow it alike; every viewer that may not
  read it gets `view::scrubbed_exile_view`: an id, `owner`, `zone`, `face_down`, `visible_to`
  and nothing else (no `def`, face 0, no P/T, no counters, no `commander_casts`, `x`/`y` 0,
  untapped, unrevealed, unattached, `controller` = owner — a stale field would fingerprint it;
  it is built field by field, so a new `CardView` field is a compile error there until it is
  decided). `visible_to` rides every view (*who* may look is public, *what* it is is not). The
  card is still **known of** by everyone (`view::knows_of`: a public zone; the scrubbed id is
  in every view), so the card trackers never answer it `no_such_card`: it carries **no
  counters** — turning a face-up exiled card down (`set_face_down`, or a move within exile
  that leaves it face down) clears them, so the looker's view can't differ from the scrub by
  them and they don't come back face up — and `counter` / `commander_cast` refuse it in
  `table::tracked_card` before reading anything about the card, by who asks alone:
  `WrongZone` to a seat it answers to (owner, looker — `table::answers_to`), `NotYourCard` to
  everyone else, so a commander and a vanilla card (casts, counters, a no-op) answer alike.
  Its `commander_casts` stay on the instance (a re-mint moves the whole instance,
  `library::rekey`) and only the looker sees them. It is handed on (or to nobody, or back)
  only by `let_look` (owner or current looker; logged naming the seats, never the card; a
  seat that is `out` is refused `Invalid` "that seat is out of the game", as `give_control`
  and `set_active` refuse one — a looker who concedes later keeps the look but, out, can't act
  on it; handing it to whoever already has it is an "already …" `Invalid` no-op), and it ends — `visible_to` back to `None` — when the card is turned face up (public,
  named) or leaves exile; an exile → exile re-order keeps it unless `face_down: false`. The
  move body (`moves::relocate`, shared by every door — `move_card`, `move_library_card`,
  `move_from_library`) re-mints through the same `Remint` record in two directions: going
  face down (exile **or** battlefield) out of a **hidden zone** — a library outside its
  shown top (judged as the action began), an **unrevealed** hand, a sideboard — whose id the
  table may have known before (`held_by: Seat(owner)`, or `Nobody` for a library card no
  peek showed; a revealed hand card, a shown top card and a public source keep their id — the
  table watched it go down), and a face-down card (exile or battlefield) going back into a
  hand, library or sideboard (every seat held its scrubbed id: `Everyone`). `patch_for` sends
  the new id in `cards` when the viewer may see it, otherwise **nothing** — never in
  `removed`, which would hand that viewer the new id. Either leak would link a public id to a
  face-down card. The old id also leaves `peeked` and `Changes::cards`. `toggle_face`
  refuses a face-down exiled card (`WrongZone`: "transformed" vs "turned over" would say
  whether it is double-faced), and on any other card the table can't read (an unrevealed hand
  card — shown to a seat or not — or a face-down permanent, `log::public_name` `None`) it is a
  **private read**: the face flips and the version moves, but **no log line** (any line would
  say the card has a back — the SPA offers "Transform" only then) and the card goes only to the
  viewers who may read it (`Changes::readers_only`: `patch_for` tells anyone `sees_def` says
  no to nothing — no id in `removed`, and no unchanged scrubbed view of a face-down permanent
  in `cards`; only the version moves for them), and `move_card` ignores — never refuses — a `face` for a card
  the actor can't read, so accept-or-refuse can't say whether it has a back. `patch_for` puts a
  card that changed *into* a zone this viewer may not see into `removed` alongside cards that
  actually left the table — indistinguishable on the wire on purpose. The log is the same
  rule in prose (`engine::log`): `move_label` says "a card" whenever the source and
  destination are both hidden (library, hand, sideboard) or the card is going face down,
  `hidden_label` says "a face-down card" / "a card" for anything the view hides (a face-down
  permanent, an unrevealed hand card — one merely shown to a seat included, since the log is
  public — any library or sideboard card, a face-down exiled card — whose arrival reads "moved
  a card to the exile face down" / "exiled the top card of their library face down", and which
  as a source is hidden: "a card" into a hand, library or sideboard, named anywhere public),
  the log names a hand card only for a public reveal (`reveal`, `reveal_hand`, bounded by
  `log::name_list`; `show_hand` says how many and to whom, never which), a draw says how many
  and never what, and
  `look_top` / `search_library` log only that they happened. A new action that can name a card
  must go through those two helpers (or a `log.rs` helper built on `move_label`, like
  `move_from_library`'s `library_move_text`, which names the cards only for a public
  destination and at most ten, "… and N more"; `reveal_top`'s `reveal_top_text` names them
  because showing them is the action, the same deliberate direction as `cards::reveal`). A move
  into a library says where it **actually** landed — "on top of", "on the bottom of", or "7th
  from the top of" (`log::library_position_phrase` + `ordinal`), still "a card" for a hidden
  one. **Where a card lands is information too:** a card that
  reaches a battlefield with no position (`move_card` / `move_library_card` with neither `x`
  nor `y`, `take_control` / `create_token` without them, `give_control`, a `clone_card` not
  beside its own original) is filed by `engine::layout` into the row for its **visible**
  face's type (for `move_card`'s optional `face`, the face it enters showing), and a card going on **face down** always takes the
  creature row (a face-down permanent is a 2/2 creature) — filing it by its real type would
  tell every viewer whether the morph is a land, a leak no view filter could catch because
  `x`/`y` are public (`engine/layout_tests.rs` pins it). Nor does a card keep a position
  off the battlefield: `moves::relocate` puts `x`/`y` back to `0.5` (where every card
  starts) on every move off it, so a morph dragged to a telling spot, bounced (re-minted) and
  later discarded carries nothing that links it to the face-down card; and **every** zone
  change to a zone other than the battlefield lands a card on face `0` (`draw` and the
  mulligan's hand → library → hand too), so a card turned over in hand never shows its back
  in a graveyard, on a shown top, or drawn back — a move within one zone keeps its face. The library is addressable only through a **peek**:
  `move_library_card` / `reorder_top` / `bottom_random` accept only ids the seat was shown
  (`SeatState::peeked` — cleared by a shuffle, a mulligan or `redraw_hand`, a draw or a card entering the
  library from another zone, wherever it lands, a `from_top` placement and a batch's included; a peeked card
  that leaves the library, is moved within it or is
  bottomed at random drops out of it alone, the rest still addressable in the relative order
  shown — their absolute positions may shift, and `reorder_top` still needs the current top n)
  **or that it shows the whole table** (its own `view::shown_top`: the owner has seen a
  revealed card exactly as the table has — `table::was_peeked` is the one predicate) and answer
  `NoSuchCard` for anything else — the same answer a made-up id gets, so a guessed id is never
  an oracle; another seat's revealed card is still `NoSuchCard` to it. `move_library_card`
  answers `NoSuchCard` for **any** card the actor does not own *before* it looks at the zone
  (`WrongZone` only for the actor's own card outside the library), so the error never says
  where another seat's card is. `bottom_random`'s order
  is drawn by the engine's RNG, never the client's. The one-shot reveal is an order the table was
  shown, so it lives and dies by the **same** helpers as the peek (`table::clear_peeked` clears
  it, `forget_peeked` trims it — draw, shuffle and mulligan route through `clear_peeked`), and
  `reorder_top` / `bottom_random` take the cards they rearrange out of it (a fully revealed
  short library must not show where a random bottom put each card) — a `bottom_random` drops
  only the cards it moves, and the rest of the reveal stays shown while it still forms the top; the standing
  `keeps_top_revealed` is never cleared by any of them — the derived top card just changes.
  **`move_from_library`** (`engine::library`) is the no-look door: `n` 1..=30 off the top or
  bottom of the actor's own library into graveyard / exile / battlefield / hand (library,
  command **and sideboard** `invalid`, refused before anything moves — the zone check is an
  exhaustive `match` on `Zone`, so a new zone must be decided there, never let through by a
  wildcard; a blind move never fills the sideboard, while a card the actor was *shown* —
  peeked, or on its shown top — may go there through `move_library_card`, held to the same
  `may_enter` rule as `move_card` (owned, not a token) and landing on face `0`; `face_down`
  only with the battlefield, which then takes the creature row, or exile, where nobody may
  look)
  — no peek is made or answered, each moved id drops out of the peek and the reveal alone, and
  whether a card goes face down is decided in one place (`moves::going_face_down`). A
  **placement** is `top` / `bottom` / `{ from_top: n }` (1-based, clamped to the bottom, `0` or
  past `MAX_DECK_CARDS` refused by **both** move doors before anything moves); it applies to
  the ordered zones — library, graveyard, exile, command — and is **ignored** by the sideboard,
  which (like a hand) keeps the order cards arrive in (still validated: a `from_top: 0` into
  the sideboard is refused like any other).
- **A refusal is no oracle: one predicate decides `NoSuchCard` for every card-addressing
  action.** A card the actor's view does not hold — `view::knows_of(card, Some(actor),
  &shown_library_cards(state))` is false: an unshown library card, another seat's
  unrevealed hand card (one not shown to the actor), another seat's sideboard card — answers
  `NoSuchCard`, the code **and** the message a made-up id gets, **before** any zone or
  ownership answer, at every door: `table::controlled` (every action on a card the actor
  must hold — `tap`, `set_position`, `toggle_face`, `set_face_down`, `let_look`, `reveal`,
  `attach`'s card, `give_control`, a `show_hand` list, `move_card` / `move_cards` via
  `moves::check_move`, `tap_cards`; it refuses **any** library card first, a shown top
  included — the library doors are the peek-driven ones), `table::known_card` (the reaches
  that insist on a zone themselves: `take_control`, an `attach` target), `table::tracked_card`
  (`counter`, `commander_cast`, `counter_cards`), `clone_card` (`sees_def`, stricter), and
  `random_card`'s `cards`; the library doors keep their own stricter rule (`was_peeked`;
  `move_library_card` refuses any card the actor does not own first). `NotYourCard` and
  `WrongZone` only ever describe a card the actor can see (a public one, a hand card
  revealed or shown to it, a shown library top). Opponents legitimately remember hidden ids —
  a draw puts every drawn id in everyone else's `removed`, a bounced permanent keeps its
  public id — so "`NotYourCard` = still in that hand, `NoSuchCard` = gone" would undo the
  face-down re-mint (probe the ids you know right after a morph: the one that vanished is the
  morph). Refusals are free, unlogged and version-neutral, so this has to hold for every
  door; a new card-addressing action goes through one of these lookups, never
  `state.cards.get` alone (`play/tests/refusal_oracle.rs` probes every door).
- **A batch is one action over the single actions' own checks and bodies — validate all, then
  mutate.** `move_cards`, `tap_cards` and `counter_cards` (`engine::batch`) act on
  1..=`MAX_BATCH_CARDS` (400, = `MAX_DECK_CARDS`) **distinct** ids; an empty list, a repeat or
  one over the bound is `invalid`. Every id is checked by the very check its single twin makes —
  `moves::check_move` for a move (`controlled` → `answers_to`, so a library card and another
  seat's sideboard or unrevealed hand card are `NoSuchCard` — the library stays peek-only — and a face-down exiled
  card answers to its owner and its `visible_to` seat; plus the sideboard's `may_enter`, the
  `sees_def` face rule, and `check_placement` once for the batch), `cards::on_own_battlefield`
  for a tap, `cards::countable` (`table::tracked_card`, then the holder) for a counter in any
  public zone, `cards::counter_step` for a counter's name/delta — **against the table before anything
  changes**: every check reads only that card's own zone, owner, controller, `visible_to` and
  faces (and the shown library tops, which no batch card — never a library card — changes),
  which no other card's move changes, and the mutate phase cannot fail, so one bad id refuses the whole
  batch and leaves the state byte-identical. Each card is then changed by the single action's
  own body: **`moves::relocate` is the one log-free move body** (`move_card`,
  `move_library_card`, `move_from_library` and each card of a batch — owner's zone off the
  battlefield, token deleted, attachments detached, resets, counters cleared on a zone change,
  peek forgotten / cleared, face down by `going_face_down` — the battlefield or exile, with the
  actor as the exile looker — and the re-mint of a card going face down out of hiding or back
  into it); its callers log. A card's re-mint re-keys that card alone, rides
  `Changes::reminted` as a single move's does (so `patch_for` filters it per viewer), and the
  batch follows the new id for its own bookkeeping; the log line names no id. Each card's `conceal`, re-mint
  `held_by` and `Changes::private_to` entry (a privately shown hand card's seats, keyed by
  its own old id) are its own `relocate`'s, so per viewer a batch tells exactly what N single
  moves would, never one card's private seats about another card — pinned by an equivalence
  test (batch vs N `move_card`s, every viewer and a spectator, into a graveyard, a library and
  exile face down), as is `redraw_hand` against `mulligan`. A `move_cards` of **one** card runs `move_card`'s own `move_card_core` (so it
  logs byte-identically, library position wording included); two or more write **one** line,
  built by `log`'s batch helpers over the very rules a single line uses — `log::public_name`
  (the one `sees_def`-for-the-public rule `hidden_label` is built on) and `log::move_name`
  (the rule `move_label` is built on), never a parallel predicate: names only when
  **every** card may be named and there are ≤ `NAMED_BATCH_CAP` (6) of them, otherwise a count
  (with the source zone when all came from one) — so a single hidden card (a hand or library
  or sideboard on both ends, face down on the battlefield or in exile) makes the line a count,
  and an all-face-down exile batch says "face down" as the single line does; into a library it says where
  (`on top of` / `on the bottom of` / `N-th from the top of`, whose library). `move_cards`
  takes no position and no `face` (front face): battlefield arrivals go through `auto_slot` one
  at a time (each placed before the next is slotted, so none share a slot); for an ordered zone
  the list is the moved block's final top-to-bottom order (`from_top: n` = the first listed
  n-th from the top of the zone **as it stands without the batch's own cards**, the block
  contiguous in list order — each card is moved to the bottom by `relocate`, then
  `batch::place_block` lifts each destination list's cards, as their own run, into place; a
  borrowed permanent goes to its owner's library and starts that owner's run, never pushing
  the actor's cards deeper — so a clamped block still keeps list order, a card already in the
  zone doesn't shift the block, and a batch of one lands where `move_card` puts it).
  **No-ops follow the single action**: `tap` refuses no card already in the requested state,
  so neither does `tap_cards`; `counter` refuses a step that changes nothing, so
  `counter_cards` skips such a card and is refused with `counter`'s own message only when
  **no** card would change — a batch of one refuses exactly what its twin does.
  `redraw_hand` shares `mulligan`'s body (`moves::hand_into_library_and_draw`: the whole
  library re-minted through the one `Changes::reminted` mechanism, the peek cleared) and says what it did ("shuffled their hand into their
  library and drew N cards"), never "mulliganed". These are **engine** batches — one version,
  one log line; the MCP `play_action`'s `actions` (§ MCP server) is a different thing, several
  actions in a row each with its own version and line, and may carry any of these as a step.
- **Ownership and shape are the only rules the engine enforces.** A seat acts on cards it
  **controls** — the battlefield by `controller`, every other zone by `owner` — and a move to
  a non-battlefield zone lands in the **owner's** list (`moves::relocate`'s `destination`), so
  a permanent taken with `TakeControl` goes to its own owner's graveyard and the loan ends
  there. The one widening of `table::controlled`: a **face-down card in exile** answers to
  its owner **and** to its `visible_to` seat (a Gonti player plays the opponent's card onto its
  own battlefield, owner unchanged; any other destination is still the owner's zone — its
  sideboard by the owner alone, `may_enter`) — only for a move, `set_face_down` and
  `let_look`, since every other caller insists on its own zone after the check
  (`give_control` / `take_control` are battlefield-only: `WrongZone`); a third seat is
  `NotYourCard`. Control moves both ways through **one body**, `cards::change_controller`:
  `take_control` (a battlefield card another seat controls, to the actor) and `give_control`
  (a battlefield card the actor controls — `controlled`'s answer otherwise — to another seat
  that exists, `no_such_seat`, and is not `out`, `invalid`) change only `controller` and the
  position; ownership, tapped state, counters, face, face-down-ness and attachments are left
  as they were, so a face-down card handed over is then seen whole by its new controller
  alone (the view's controller rule). **A copy is of what the actor can see:** `clone_card`
  takes any seat's battlefield / graveyard / exile / command-zone card, gated by
  `view::sees_def` — the one predicate `view::card_view_with` filters with, given the same
  shown-library-top set (`view::shown_library_cards`), so a new kind of hidden card is one
  change there and copying follows — and a card the actor may not read (another seat's
  face-down permanent, an unrevealed hand card, any library card outside its owner's shown
  top) answers `no_such_card`, the answer a made-up id gets, never an oracle; a hand card it
  may see is `wrong_zone` (a copied spell has been cast — it is on a battlefield or in a
  graveyard). **The copy's zones are the four public ones, not "anything readable":** a card
  shown on top of a library (`reveal_top` / `keep_top_revealed`) is readable by every seat
  (`sees_def` true, the view sends it whole) but is `wrong_zone` to `clone_card`, like a
  revealed hand card — the zone check is an exhaustive `match` (`library_tests.rs` pins it:
  shown top → `wrong_zone` for its owner and another seat, the unshown card below →
  `no_such_card`). The
  copy is the actor's token: the `def` (never a commander), plus `face_index`,
  `power_toughness` and face-down-ness only from a battlefield source — never counters (a
  battlefield source's included: a copy doesn't copy counters), `commander_casts` (0),
  attachments or tapped state. A face-down exiled card follows `sees_def` like every other
  card: only its `visible_to` seat may copy it (anyone else — its owner too, when it may not
  look — `no_such_card`), and the copy, a public face-up token, shows the table the card, so
  its log line names it ("… copied X from B's exile": a reveal the looker chose, as turning it
  face up would be); the original stays face down.
  The **sideboard** is reached by plain `MoveCard` only (its owner sees it whole, so no
  peek): out of it to any zone, and into it only a card the actor **owns** that is not a token
  (`moves::may_enter` → `NotSideboardable`, nothing changed) — a borrowed permanent or a token
  never waits outside the game. Every other card action is refused on a sideboard card —
  `WrongZone` for those that address a card where it sits (`Counter` and `CommanderCast`
  included: the sideboard is no public zone, and a card moving into or out of it loses its
  counters like any zone change — its `commander_casts` survive, seen by its owner alone while
  it is there), `NoSuchCard` for `ReorderTop` /
  `BottomRandom` (their ids must come from the last peek, which never holds one); `ToggleFace`
  is `WrongZone` too (the owner already sees both faces, and a flip nobody can see would only
  put a hidden id in everyone else's patch). Draws, shuffles, mulligans and the two library
  reads never touch it, and a card put into the library from it clears the peek like any other.
  Nor is it a public zone for the reaches across the table: `view::sees_def` is true there
  for the owner alone, `clone_card` answers another seat's `NoSuchCard` first (`sees_def`)
  and refuses the actor's own as `WrongZone` (a token copy would show the table
  a hidden card), `TakeControl`/`GiveControl` answer the same pair — and so does
  `CommanderCast`, through `tracked_card` before ownership (the one `knows_of` rule
  above) —, every token (the token
  dialog's emblems, dungeons and helper cards, every copy) is `NotSideboardable`, a `MoveCard`
  out of it honours `face` exactly as from a hand, and one into it lands on face `0`. A
  companion is a public command-zone card like any other there: its owner may put counters on
  it (no `CommanderCast` — it is not a commander). A seat
  changes only its **own** life, player counters and commander damage taken
  (the damage map is keyed by the *source* seat but written by the seat that took it, as at a
  real table). Host-only verbs are `Start` (a socket frame, not an `Action` — it needs the
  database), `SetActive` and `EndGame`; `Concede` finishes the game when it leaves one seat
  standing. **An out seat is never left holding the table:** everything but `Chat` from an
  out seat is `SeatOut` (`engine::apply`), so a concession by the active seat that doesn't end
  the game passes the turn on in the same action — `players::advance_turn`, the one walk
  `PassTurn` uses too (next seat still in by table order, wrapping, count +1, `Untap`), one
  version and one log line — and an out **host** keeps exactly `SetActive` and `EndGame`
  (still `Playing` only), while `SetActive` refuses an out target (`Invalid`). A `delta` the
  clamp swallows whole (life at its floor/ceiling, a player counter / commander damage / card
  counter decremented at zero or incremented at `MAX_TOTAL`) is refused `Invalid` before
  anything is written — never a logged no-op — each arm with its own "already …" message (point
  (5) of the next rule). A seat owns at most `MAX_SEAT_TOKENS` (400, = `MAX_DECK_CARDS`) **live tokens** — those it
  owns on the battlefield, `clone_card` copies included — so `create_token` (≤ 20 a call) and
  `clone_card` are refused `Invalid` ("a seat can have at most 400 tokens on the table",
  nothing made, never cut short) past it (`cards::check_token_room`): a token rides every
  snapshot to every viewer, and 20 a frame at the socket's rate would otherwise grow the table
  without end. A **token** (`def.is_token`) leaving the battlefield is deleted, not moved
  (`Changes::removed`) — including a token *printing* loaded from a decklist, which is what
  `is_token` on the `CardDef` is for. Everything else about Magic — priority, timing, the
  stack (not modelled), legality, whether that creature could really attack — is **not
  enforced anywhere**, deliberately; this is a manual table, the log is the record, and
  "fixing" that would be a different product. Said once here so no future rule-check has a
  precedent to cite.
- **Every random outcome at the table is the engine's draw, announced once to everyone.** A
  roll (`count` dice), a coin, `random_from_hand`, `random_card` and `random_player` draw
  their result inside `engine::apply` from the room's `PlayRng` — never supplied, chosen or
  seeded by a client, and nothing about a draw goes back privately — over candidates
  enumerated in a fixed order from the state (hand order, zone order, `turn_order`), and log
  it as **one** `LogKind::Random` line for the whole table (one version, however many dice
  or cards; a refusal is decided before anything is drawn). `random_from_hand` is the hand
  **owner's** alone (no seat parameter): it picks without replacement (`PlayRng::sample`)
  over the **whole** hand — a revealed card, one shown to a seat and a hidden one weigh the
  same — in random order, and its line names the picks only (never a position), so it says
  nothing about which slots they came from; it moves a discard / exile **face up** through
  the log-free move body (`moves::relocate`, the one `move_card_core` logs; this action logs
  its one line — and, exactly like an ordinary face-up hand → graveyard / exile move, no
  re-mint: the table watches it land; with the action's one `PlayRng`), so `relocate`'s
  `table::conceal` ends a reveal or a `show_hand` show on the way out exactly as for any move;
  a `reveal` sets the **same** `revealed` flag `reveal` / `reveal_hand` set, through the one
  writer `table::set_revealed` (a card's `shown_to` is left as it was — a reveal never ends a
  show), so it renders, patches and ends (leaving the hand, a concede) like theirs, and over a
  non-empty hand every card of which is already revealed it is `reveal_hand`'s own refused
  no-op (`invalid` "your hand is already revealed", decided before anything is drawn) — a
  partly revealed hand is drawn over whole, a pick already revealed staying so; its
  outcomes exactly discard / exile / reveal — never the sideboard, a library or the
  battlefield (an exhaustive match pins it) — and names only cards that land somewhere public
  or become revealed — through `log::move_label` / `log::hidden_label`, never `def.name`
  directly. `random_card` reads a public pile only (graveyard / exile, any seat's; `sideboard`
  is `invalid` like every other zone), draws only among cards a spectator may read —
  `view::sees_def` with no viewer and the shown library tops, the view's **one** readability
  rule, which `log::hidden_label` asks too — so a **face-down exiled card is never a
  candidate, never picked and never named**, not even when the actor is its owner or its
  `visible_to` seat (eligibility is the public's view, not the actor's); naming one in `cards`
  is the same `invalid` "the table can't see that card" any unreadable pile card gets (its
  back and id are on the table for everyone — no oracle beyond what the pile shows), and the
  subset line's "K of the M cards" counts only readable cards as M, so the announced odds say
  nothing about the face-down ones — and **only announces — it never moves or changes a card**, even the
  actor's own: ownership stays with the ordinary move. An id in `cards` the actor cannot know
  is there (a library card, another seat's hand or sideboard card) is `no_such_card`, the
  answer a made-up id gets (`view::knows_of` decides "knows it is there"), so `cards`
  is no existence oracle. `random_player` only announces too (never sets the active seat) and
  picks among seats not `out`; like every action, all of these are refused to an out seat
  (`seat_out`), and a spectator has no seat to send them from. A shuffle and `bottom_random` have no outcome to show
  and stay `Action` lines.
- **Counters, cast counts, designations: what the engine records, never automates.**
  (1) **Counters live only on cards in a public zone** — battlefield, graveyard, exile,
  command, a companion waiting there included. One check, shared by `counter` and
  `commander_cast` and run before any ownership answer: `table::tracked_card`, over the view's
  own readability rule (`view::knows_of` — `sees_def` with the shown library tops, or a public
  zone): a card the actor's view does not hold (an unshown library card, another seat's
  sideboard or unrevealed hand card) is `NoSuchCard`, like a made-up id, so neither is an
  existence oracle; a readable card in a hidden zone — a hand card, the actor's own
  **sideboard** card, a library top shown by `reveal_top` / `keep_top_revealed` (readable by
  every seat, so `WrongZone` for every seat, as `clone_card` answers it) — is `WrongZone`. A
  new readability rule is a change to `view.rs`, never a parallel one here. And **every zone
  change clears them** (`from != to` in `moves::relocate`, which every move goes through —
  `move_card`, `move_library_card`, into and out of the sideboard, and every no-look
  `move_from_library` (mill, exile, manifest, to hand) — and `draw` / `mulligan`; CR 400.7, a
  card that changes zones is a new object),
  so no hand, library or sideboard card ever carries one and a suspended card gets its time counters after it lands in
  exile. A move within one zone and a change of control (`take_control` / `give_control`, one
  `change_controller` body, no zone change) keep them; a `move_card` with a `face` (a back face
  played from anywhere) is a zone change like any other and clears them. Off the battlefield the holder is
  the owner, so only the owner counts on it (`controlled`, unchanged). A new path that moves a
  card between zones must clear them too. A **face-down card in exile** takes none (refused in
  `tracked_card`, by who asks alone — see the hidden-information rule) and turning one face
  down there clears them. **A card carries at most `MAX_CARD_COUNTERS` (12, =
  `MAX_PLAYER_COUNTERS`) names**, checked in the one per-card step both doors share
  (`cards::counter_change`): a step putting a **new** name on a card past that is refused
  (`Invalid` "a card can carry at most 12 kinds of counter"), and a new name is held to
  `players::counter_name_fits` — the player counters' bounds (no control character, ≤ 48
  bytes) — while a name the card already carries always moves (a table saved before the bounds
  keeps working; card names are stored as typed, trimmed, never normalised). A batch never
  skips such a card (it would change): it refuses whole — every patch resends a changed card's
  whole `counters` map, and the MCP caps' worst case is pinned at 12 names a card.
  (2) **`commander_casts` is a per-card field, not a
  counter**: it survives every zone change (a commander parked in a sideboard keeps it — seen
  by its owner alone while there, since nobody else gets that card's view) and a library
  re-mint (`library::remint` moves the whole instance under its fresh id, so shuffling a
  commander into the library keeps its tax; the count is shown only to a viewer who may read
  the card — a shown library top to everyone, like its name — so it pairs no old and new id
  for anyone), only the **owner**
  moves it (`commander_cast`, on a face-up `def.is_commander` card in a public zone — never a
  companion, `0..=MAX_COMMANDER_CASTS`), a `clone_card`
  copy starts at 0, and `view::card_view_with` zeroes it for a face-down card seen by anyone but its
  controller, and `scrubbed_exile_view` for a face-down exiled card seen by anyone but its
  `visible_to` seat (only a commander has one — a tell); every re-mint, `relocate`'s face-down
  ones included, keeps it (`library::rekey`, after the zone change has cleared the counters). (3) **Player counters are bounded free
  text**: `players::player_counter_name` (trim, collapse whitespace, lowercase, 1–24
  characters (`MAX_COUNTER_NAME`) and at most 48 bytes (`MAX_PLAYER_COUNTER_NAME_BYTES` — the
  summary can only shed log lines, so its worst case needs a byte bound), no control
  characters) is the one normaliser, `PLAYER_COUNTERS` are only
  suggestions, and a seat holds at most `MAX_PLAYER_COUNTERS` (12) non-zero names — a new 13th
  is refused, an existing one still moves (the MCP caps' worst case is pinned at that bound).
  The life-counter tool's own vocabulary (`lib/lifeCounters.ts`, `life_events.counter`) is a
  different feature and is not coupled to this. (4) **Designations and day/night** are
  `RoomState.table` (`TableState`, carried whole by every `Snapshot` / `Patch` like `turn`, so
  an action that changes only it still makes a valid version-plus-one patch) and seat flags
  `SeatState.flags`: any seat still in the game **takes** the monarch / the initiative (from
  whoever had it) or sets day/night; only the holder gives a designation up; a seat sets only
  its own flags. Nothing is automated (no draw, no venture, no CR 724.4 hand-off). A seat that
  **concedes** — the only path that sets `out` — leaves its designations **unclaimed**, said in
  the concede's own single log line (before the winner or the turn it passes on: "Alice conceded
  — the monarch is unclaimed — Cara's turn (turn 4)"); its flags stay. `start_game` clears `table` and every
  seat's flags. (5) **A no-op is refused, consistently**: `life`, `player_counter`,
  `commander_damage`, `counter` and `commander_cast` whose clamped total equals the current one,
  and a flag / day-night set to its current value, answer `ActionError::Invalid` with the
  arm's own message, in the style the life / counter / commander-damage arms set ("life is
  already at its minimum", "that counter is already at zero", "that card has none of that
  counter to remove", "that commander damage is already at zero", "that commander hasn't been
  cast", "that cast count is already at its maximum", "it is already day", "you already have
  the city's blessing", `set_designation`'s "you already hold that" / "you don't hold
  that", and `let_look`'s "you may already look at that card" / "that seat may already look at
  that card" / "nobody may look at that card already") — no version, no log line. (`set_face_down`
  to the face it already shows is not a no-op refusal, on the battlefield or in exile alike.) One rule, no shared string: a new total-changing arm
  refuses its no-op the same way. Every new key is `#[serde(default)]`, so an older persisted table loads.
- **The room socket checks no `Origin`, because it reads no cookie.** Its one credential is the
  seat token in the `hello` frame, so a page on any origin that opens it is a spectator like
  anybody with the code, and the packaged app connects from its own origin. Anything that ever
  authenticates the handshake itself by cookie must add an `Origin` check
  (`play_ws::a_foreign_origin_changes_nothing_about_who_the_socket_is`).
- **A seat, not an account, is the unit of authorization — and the invite code is not a
  credential.** A guest joins with nothing but a display name, so everything a seat does is
  proved by its **seat token**: 32 CSPRNG bytes through `auth::secret`, stored only as a
  SHA-256 digest (`play_seats.token_hash`), shown exactly once by the `JoinResponse`, and
  presented in `X-Play-Seat` (`tokens::SEAT_HEADER`, mirrored by `PLAY_SEAT_HEADER` in
  `web/src/lib/api/play.ts`, and in `router::cors_layer`'s `allow_headers` — a credential that
  rides a custom header is invisible to the direct cross-origin dev mode described in
  `docs/operations.md` unless the preflight allows it). A missing token, a wrong token and a seat id belonging to
  another room all answer the **same** `401 invalid_seat_token` — one rejection, so nothing
  reveals which seats exist. Optional auth is the `MaybeUser` extractor (`auth/extractor.rs`):
  no `Authorization` header at all is a guest, a header that is present but bad is still the
  usual **401** (an expired token must never silently demote a player to a stranger), and a
  valid **API key is a 403** — play is an interactive SPA feature, the call `/api/alerts`
  makes. Opening, listing and closing a room take `SessionUser`; a non-host `DELETE`, and any
  unknown code, is a **404, never a 403**, because the code is shareable and must not become
  an existence oracle. The `DELETE` is nonetheless wired in the router's **public** group, not
  the `private` one: axum has one method router per path and it shares the public by-code
  read's path, so it is per-IP limited rather than per-user. That costs nothing — it is a
  host-session route either way — but it is why the two halves of this tool are not simply
  "the three session routes and the rest". Join resolution is a fixed order and the order is
  the point (`seats::join_room`): (1) a `seat_token` naming a seat of this room re-takes
  **that** seat with the token unchanged (a reload must not cost you your chair); (2) otherwise
  a signed-in caller who already holds a seat re-takes it with a **rotated** token — the old
  token stops *authenticating*, but an already-open socket on the other device is **not**
  closed: sockets authenticate once, at `hello`, so the other tab plays on until it next
  reconnects and then fails `4003`, at which point the SPA re-joins. "Kick my other tab" is not
  something this buys, and a change that made rotation close live sockets would need the
  reconnect story thought through first; (3) otherwise a new seat, which needs a lobby, a free
  chair (`MAX_PLAYERS`, lowest free `seat_index`, re-read inside the transaction) and a name.
  Loading a deck, readying and leaving are lobby-only (**409** afterwards, `require_lobby`),
  the host may not remove their own seat, and `source: "deck"` additionally needs the session
  to be the seat's own account (a foreign deck is `load_deck`'s 404).
- **An assistant seat is the one seat an account owns instead of a token — and it never
  touches the account's own seat.** Playing against your AI assistant (`mcp/tools/play/`, §
  MCP server) seats it at a chair of its own: `play_seats.assistant_user_id` names the account
  whose MCP credential seated it, and its `user_id` stays **NULL**, so no `user_id` lookup — the
  join's re-take-and-rotate (step 2 above), the room list, `viewer_seat`, the host check,
  `registry::start`'s `is_host` — can ever resolve to it; the user's seat and token are never
  rotated or re-taken by it. Its seat token is minted and discarded (the column is NOT NULL),
  so no socket can `hello` as it and nothing presents it over REST: it is authorized only by
  the account owning it, room code → that seat (`assistant::assistant_seat_for`). Only an
  account that hosts the room or holds a seat in it may bring one (anyone else gets the
  unknown code's not-found, so an assistant can't be dropped into a stranger's room by code),
  at most one per account per room (`idx_play_seats_room_assistant`, re-checked in the
  transaction, a lost race answering the winner's seat; a chair lost to a concurrent join is
  retried `SEAT_ATTEMPTS` (3) times, then the human join's own `409` — both backstops told
  apart by re-reading, never by error text, through `db::is_unique_violation` on SQLite and
  Postgres alike, and executed deterministically by `join_races` on both backends). Otherwise it is an ordinary chair: it
  counts towards `max_players`, joining and loading a deck are lobby-only, `load_deck`'s
  ownership check accepts the assistant seat's account (`resolve_own_deck`, then `load_deck`
  for that account — a foreign deck is "deck not found"; a deck in play against the
  assistant at another seat is the deck seal's refusal, § MCP server), the host can remove it,
  and the
  engine treats it like any seat — never the host, so `Start` / `SetActive`
  / `EndGame` stay with the human. The flag rides `SeatState.is_assistant` (`#[serde(default)]`
  for older persisted tables), `SeatSnapshot` and `SeatView` (ts-rs), so both lobby and table
  badge it. Its moves go through the same choke point as a socket's
  (`registry::apply_for_caller` / `apply_batch_for_caller` and `apply_action` share
  `apply_and_fan_out`; the former also hand the request its own seat's patch of each move,
  `CallerMove` / `CallerBatch`), and its reads are
  `view::snapshot_for` with **its** seat as viewer, a peek answered to the calling request.
  Every write that fans out to the sockets also bumps the room's change notifier
  (`Room::notify`), which is what the MCP read's bounded wait sleeps on — never a poll, never
  holding a lock or a connection. **It leaves with its account's own seat:** "only a player at
  the table may have one" is checked when it is brought **and** on every later call
  (`assistant_seat_for` re-runs `at_the_table`), and `seats::remove_seat_for` — the one path a
  seat is removed by, REST leave/kick and `leave_play_room` alike — deletes the account's
  assistant seat in the same room in the same statement when an account's human seat goes
  (and the account does not host the room), closing both through `close_seat` so sockets and
  waiters are told. **The seats are also what the MCP deck seal reads** (§ MCP server): a
  seat's `deck_source = "deck"` + `deck_ref` names the deck in play there, so a seat going
  (a kick, its account's seat leaving, the room closed — but **not** the assistant's own MCP
  leave, which leaves a lobby-only tombstone) or a game ending lifts the seal on it — keep `deck_ref` the deck id for a `deck` load, and the room's `updated_at` bumped by
  every write and every sweep of a changed table (the seal's 12 h idle bound reads it).
- **Deleting an account closes the tables it hosts and gives up its seats elsewhere**
  (`handlers/tools/play/account.rs`). None of the play tables has a foreign key to `users`, so
  both halves are explicit: on the deletion's transaction the hosted rooms go with everything
  in them, and the account's own and assistant seats and tombstones go from every other room,
  whatever its state; after the commit the hosted rooms close like a host's delete, a lobby is
  re-pushed, and at a running game the seat **concedes through the engine**
  (`registry::apply_for_caller`), so a turn never waits for a player who can't return. The other
  host's table state keeps the seat's display name and cards, as it does a guest's.
- **The live table is in memory; the row is a debounced snapshot.** `registry::PlayRegistry`
  (`AppState.play`) holds one `Room` per live table behind a `tokio::sync::Mutex`; the socket
  loop mutates it directly, because a tap that fans out to four players must not cost a
  `SELECT` + `UPDATE` of a multi-hundred-kilobyte JSON blob. Durability is the sweeper
  (`spawn_sweeper`, from `tasks::start`, **not** the router): dirty rooms are written back to
  `play_rooms.state` every `SWEEP_INTERVAL` (2s) and a room **idle** for `EVICT_AFTER`
  (10 min) is persisted and dropped — idle meaning no socket, no assistant wait in flight and
  no assistant read or move (an assistant seat has no socket, so its activity restarts the
  same idle clock, `Connections::touch`). **A room is only ever evicted after a write that
  actually succeeded**: a failed write-back leaves it dirty *and* in the map so the next tick
  tries again, because dropping it would trade the live table for a row that is minutes
  stale — the one way this debounce could lose a whole game rather than a couple of seconds of
  one; and since the write and the removal are separate steps, the removal re-checks under the
  map lock, with the room's table lock only *tried* (never awaited under the map lock): a room
  locked right now, dirty again or no longer idle stays. A row that no longer exists (the room
  was deleted) counts as written, so an orphan can't sit in memory retrying forever. A crash therefore costs at most a couple of seconds of a manual game — stated, bounded,
  and the price of the hot path. Hydration is lazy and one-way (`room_for` reads the column on
  first touch; a `state` that no longer parses yields a room with **no table** rather than a
  failed request, so the host can start again), and **presence is never read back out of the
  row** — the live sockets are the only source, so hydration zeroes every
  `SeatState.connections` and `registry::start` seeds them from the registry's live counts
  (as a 0/1 flag, since only the 0↔1 transitions are ever told to the engine). Outside those
  two points `engine::set_connected` is the only writer of that field (an assistant seat,
  which has no socket, is lit through it too — on its first MCP read or move,
  `registry::mark_present_locked` — and never dimmed). Starting a game is the
  one synchronous write (`registry::start` persists `status = playing` before the snapshots go
  out) because every later REST read and every reconnect resolves against it — so the table is
  installed **only after** that write succeeds, and a `start` that finds a table already
  installed is `not_lobby`, decided under the same lock that installs it (two host tabs must
  not each deal an opening hand). One lock order, always: the table mutex before the
  `connections` mutex, never the reverse; outbound frames go to an unbounded per-connection
  channel drained by that connection's writer task, so a slow client back-pressures itself and
  never the room. A socket is attached to the room the **map** holds, re-checked under the map
  lock as it registers (`register` re-inserts or adopts), so a reconnect that raced an eviction
  can never end up on an orphaned table nobody else can reach — and an assistant's read, move
  and wait do the same under the **table** lock (`registry::adopt`: still live; evicted with
  nothing newer → put back, since it was persisted before it went; superseded → retry on the
  live room; closed — `Room::closed`, set before `close_room` drops it — → the tool's "room not
  found"), so a move the assistant was told about is always on the table the sweeper writes.
  Lock order stays table → map (adopt) and map → *tried* table (eviction), never a blocking
  map → table.
- **The lobby and the table are one shape.** A room in `lobby` has **no `RoomState` at all** —
  it *is* its seat rows — so the socket sends `lobby` frames until the game starts and
  `snapshot`/`patch` afterwards. Both the REST reads and the pushed frames build their
  `RoomSummary` through **one** `summary_from` (`handlers/tools/play/mod.rs`), so a page that
  polled and a page that was pushed can never disagree; `viewer_seat` is stamped per reader
  (`summary_for_viewer` for a REST caller, `conn.seat` in `push_lobby`) and is the only part of
  the summary that varies. Every REST write that changes who is at the table ends in a
  `push_lobby` — and so does a seated socket connecting or disconnecting **while the room is
  still a lobby**, because a lobby has no table to record presence on: its connection set *is*
  the presence, so the dots only move when a fresh summary is pushed (one seam,
  `play::push_lobby`, for both). Once the game starts, presence is a seat field and rides a
  patch instead. That is why the lobby never polls: the SPA's by-code query (`usePlayRoomQuery`)
  turns its `PLAY_ROOM_POLL_MS` poll **off** while the socket is open, so there is exactly one
  live source at a time.
- **The socket's own contracts: the first frame, the close codes, and the version gap.** The
  upgrade is unauthenticated — a browser WebSocket carries no headers — so the credential rides
  the first frame: `hello` within `HELLO_TIMEOUT` (10s) or close **4001**; a `seat_token` that
  names no seat of this room closes **4003** rather than demoting to spectator (a stale token
  must be visible to the player); no token at all is a first-class **spectator**. A
  server-initiated goodbye (room deleted, seat removed) sends a `closed` frame and closes
  **4004** (`CLOSE_ROOM_GONE`); a client that ignores `too_fast` `MAX_CONSECUTIVE_REJECTS`
  (200) times in a row closes **4008**. Everything in the `4xxx` range means "final, do not
  reconnect" to `lib/playSocket.ts` — a new code must stay inside it and mean the same thing,
  which is exactly why the two failures that are **ours** stay outside it: a database error
  during the `hello` lookup closes **1011** with a `closed { reason: "internal" }` (reporting
  it as `4003` would tell the SPA to throw away a seat token that is perfectly good), and a
  connection that has sent nothing for `IDLE_TIMEOUT` (90s — the SPA pings every 25s) closes
  **1001**, so a peer that vanished without a close frame stops holding its seat "connected".
  A socket being closed keeps **reading** the peer until its writer has flushed
  (`drain_until_written`): a socket closed with unread bytes in its receive queue is reset, and
  a reset takes the close frame — the code all of this is written in — with it. The opening and
  `resync` snapshots are built **and enqueued under the state lock**
  (`registry::send_snapshot`), never built, released and then sent, or a patch applied in
  between would land on that connection's queue ahead of the older snapshot it is a delta from.
  Patches are ordered, not addressed: a client that receives a `patch` whose `version` isn't
  its own `+ 1` must send `resync` and take the fresh `snapshot`, never guess — that is the
  whole reason `apply` bumps by exactly one, and `stores/playRoom.ts` is the only implementation
  of it.
- **The socket bypasses both HTTP limiters, so it has its own.** The per-IP and per-user
  middlewares run on requests; after the upgrade there are none, so `ws.rs` carries a
  per-connection token bucket (`FRAME_RATE` 20/s, `FRAME_BURST` 40; `handlers/tools/play/bucket.rs`, the same
  meter an assistant seat's MCP moves are charged to, per move — § MCP server) that answers an over-rate
  frame with `error { code: "too_fast" }` rather than dropping it silently — not the shared
  `governor` limiter, which is keyed by IP or user and outlives the request. It meters **every
  inbound frame**, not just `action`: `hello`, `resync`, `ping`, a binary frame and text this
  protocol can't parse all cost a token, because the cheapest frame to send (`resync`) is the
  most expensive to serve — a whole snapshot each. A snapshot request is additionally
  throttled to one per `RESYNC_INTERVAL` (2s) per connection, over which it is answered
  `too_fast` instead of with a snapshot (a repeated `hello` is the same frame and shares the
  throttle). The upgrade itself sets `max_message_size` / `max_frame_size` to
  `MAX_FRAME_BYTES` (64 KiB): tungstenite's default is 64 **MiB**, which is not a bound a
  connection outside both HTTP limiters may keep. The keepalive is a protocol-level WebSocket
  **ping** every `PING_INTERVAL` (30s), answered by the peer's stack; the JSON `pong` frame is
  only ever the answer to a client's own `ping`. The guest-facing
  REST half rides the per-IP arms instead (`IpRoute::PlayPublic` ~60/min for the room read,
  deck load, ready, leave and the upgrade itself; `IpRoute::PlayJoin` ~20/min for `join`, split
  out because it is the one route that writes a row per call), matched **structurally** in
  `from_path` — the room code is attacker-chosen, so a code spelling `join` must not land in
  the other class. The host's session routes sit in the router's `private` group and are
  per-user limited like every other authed route. Every play route is `no-store` and none are
  in OpenAPI (`INTENTIONALLY_UNDOCUMENTED`).
- **A decklist is resolved once, at load time.** `decks::resolve_deck` turns one of the
  caller's decks, any precon slug, or a pasted list into a `Vec<CardDef>` stored on
  `play_seats.deck_json`, so `start_game` is a pure in-memory build with **no catalog query on
  the path**. Each source reads where a card starts off the structure the rest of the app
  already uses rather than inventing a rule (`decks::slot_of_section` for the two with section
  names): a deck splits by `handlers::decks::deck_zone` (so a deck that shows a commander on
  its page seats one here) **plus** `is_companion_section_name` — one seam beside `deck_zone`,
  which keeps filing `Companion` beside the sideboard for every other reader — after its
  `is_maybeboard` **column** has dropped the maybeboard, whatever that section is called (a
  flagged section named "Sideboard" never becomes one); a precon by `precon_deck_cards.board`
  (`commander` → command zone, `side` → sideboard; upstream has no companion board, so a precon
  never seats a companion); a pasted list by the section headers the shared `deck_import` text
  grammar already parses, resolving each name to the newest printing — and there, where the
  maybeboard is a *header* rather than a column, `handlers::decks::is_maybeboard_section_name`
  drops it, because the text grammar normalises `Maybeboard`/`Considering` to a header
  `deck_zone` would otherwise read as an ordinary main-deck section. The maybeboard is skipped
  **first**: its cards are not counted, not looked up, and a name in it the catalog has never
  heard of does **not** fail the load — a maybeboard is a shortlist of cards you are not sitting
  down with. A **companion** (`CardDef.is_companion`) starts in the command zone in **every**
  format, public and *not* a commander (no commander damage, not in the lobby's `commanders`);
  a **sideboard** card (`CardDef.is_sideboard`) starts in the seat's hidden sideboard. Both are
  brought to the table, so both are resolved and counted. Outside `FORMAT_COMMANDER` the
  commander split is simply not applied — a `constructed` room shuffles those cards into the
  library. The two flags are `#[serde(default)]` on the `CardDef`s in `play_seats.deck_json`
  (as `SeatState.sideboard` is on the persisted table), so a list or a table saved before them
  still loads — no migration. Both finishes of a printing are the same card at a table, so
  `quantity + foil_quantity` copies are pushed flat (each copy gets its own instance id at
  `start_game`). `MAX_DECK_CARDS` (400) and a list with no card for the deck proper (only a
  sideboard or a companion is "no cards to play with") are **422** — and the cap is checked
  against the **summed quantities of everything the seat brings** (deck, command zone,
  companion and sideboard), **before a single `CardDef` is built** (`materialise`), so a
  pasted `9999x Island` is refused by arithmetic rather than by first allocating what it asked
  for. An unresolved name in a section that *is* brought (a sideboard or companion included) is
  a **422 naming it** — never a silently shorter deck, because finding out mid-game that you sat
  down with 97 of your 100 cards is worse than being told now. The lobby's `SeatView` counts the
  deck proper in `deck_card_count` (companion and sideboard not in it) and adds
  `sideboard_count` and `companions`, all through the one `summary_from`.
- **On the SPA, the table is Pinia, not vue-query.** A socket is not a query: `stores/playRoom.ts`
  owns the live table (fold `snapshot`, fold `patch`, request **one** `resync` per gap — the
  latch clears when the snapshot lands, and out-of-order patches in between are dropped, so a
  gap can never fan out into a snapshot storm) and `lib/playSocket.ts` owns the wire (hello,
  backoff 1s→10s, a `4xxx` close is final), so each can be tested with a fake of the other.
  `usePlayRoomSession.ts` owns recovery: a seat token is forgotten only on a definitive
  `401`/`404` from the join-with-token (a 5xx or a dead network keeps it and offers a retry,
  so a guest is never seated twice), a `4003` close means the token was rotated — a signed-in
  player re-joins by account and reconnects, a guest is shown the join card — and
  `forgetAllSeatTokens` runs on every identity change so a seat never outlives the account
  that took it. `composables/usePlayRooms.ts` is the REST half and is
  split down the middle on purpose — the host's room list and create/delete are
  `useAuthedQuery`/`useAuthedMutation`, while the by-code read, `join` and every seat-scoped
  write are plain `useQuery`/`useMutation` with the session token passed only when there is one,
  because a guest's `authFetch` would never run. Every key family starts with `play` so
  `useAuthCacheReset` wipes the per-user half on an identity change. A guest's only proof of
  their seat is the token in `localStorage` per `(game, code)` (`lib/playSeat.ts`, guarded reads
  like `persistedRef`) — losing it loses the seat. A card renders as an **image** only when its
  `def` carries a `card_id` **and** `has_image`; otherwise it is a text card (`PlayCard.vue`),
  which is also how an ad-hoc token typed in at the table renders — never a request that 404s.
  What a card's menu may even offer is the pure matrix `menuActionsFor` in `lib/playTable.ts`
  (seven zones × mine/theirs × format), not `v-if`s in the component, and it only decides what is
  *offered*: the server validates everything again. A **sideboard** card offers playing it (face
  up or down) and the moves out — nothing else (the engine refuses every other verb there); "To
  sideboard" is offered only for a card I own that isn't a token (`canSideboard`, the same check
  the rail's sideboard pile applies to a drop, so a `not_sideboardable` is never invited); the
  command zone stays Commander-only as a destination except for a companion
  (`is_companion`, badged in the command zone by `isCompanionInCommand` — never treated as a
  commander). My sideboard pile shows only while `sideboard_count > 0`; other seats' sideboards
  are a count only (the opponent board and the phone chip), never a list or a button.

## External ids, shopping lists and exports

- **External ids are per-printing provider data, and a bulk-buy link is rows, not a URL**
  (issues #686/#292). `cards` holds Scryfall's `tcgplayer_id`/`tcgplayer_etched_id` (the TCGCSV
  join key) and, since `m..083`, `multiverse_ids` (comma-joined, one per face), `mtgo_id`,
  `mtgo_foil_id`, `arena_id`, `cardmarket_id` — all provider columns, so `flush_cards`' deny-lists
  stay untouched and a NULL means "no mapping" (an Arena id exists only for an Arena printing).
  They ride **`CardDetailResponse` only**, never the shared `Card`, and are never unioned from a
  folded foil-★ star (a different product). Three readers: the Archidekt export's
  `Multiverse Id`/`MTGO ID` columns (`0` only where the printing has none — Archidekt's own
  default; a foil row takes `mtgo_foil_id` first), the card page's deep links
  (`web/src/lib/buyLinks.ts`: TCGplayer + Cardmarket by product id, Gatherer by multiverse id,
  each falling back to the name search / hidden when the id is absent — never a dead button), and
  the wish list's **shopping list** `GET /api/wishlist/{game}/buy-list`
  (`handlers/shared/buy_list.rs`, the one wish-list read with **no collection twin** — you don't
  buy what you own). That read is the listing's own query through `resolve_holdings_list` +
  `wishlist_query` (so "buy what's on screen" is the filtered grid), capped at 500 card rows with
  the totals + `truncated` on the wire (a holding whose card row is gone counts for neither, so
  `truncated` only ever means the cap), in the per-user **Analytics** rate-limit class like the
  export it is shaped after, and carries the wanted sealed products (by their TCGplayer product
  id) **only on an unfiltered request** — every card filter is a card filter, and the browse grid's
  button passes `cards-only` so a plain `/cards` browse doesn't drag them along either. It answers
  rows with `tcgplayer_id`, not store URLs: the stores are `web/src/lib/bulkBuy.ts` — TCGplayer's
  mass entry (`?c=` rows `{qty}-{productId}` / `{qty} Name [SET] number`, `||`-joined, a format
  read off TCGplayer's own bundle and pinned by the spec; the row cap doesn't bound the *link*, since
  a name-form row is 40–70 encoded characters, so the builder also stops at a byte budget
  (`MASS_ENTRY_URL_BUDGET`) and the note says what it left off) and MTG Mate's decklist search,
  which has **no verifiable URL prefill**, so that option copies the `{qty} Name` list and opens
  the page. Beside them, `BuyListDialog`'s store-less **"Copy list"** (every source and game, any
  list with rows, opening nothing) copies `buyListText`: one line per printing and finish in the
  card `.txt` export's own grammar (`N Name (SET) 123`, the foil copies a second line tagged
  ` *F*` — `card_export.rs` `text_row`, read back by `collection_import::text_list`), then any
  sealed products as `N Name` — so a paste names the exact printing; change both together.
  The one exception to "rows, not store URLs" is the MCP `get_buy_list`, whose
  assistant has no SPA to build the link: `mcp/tools/buy_list.rs` rebuilds the TCGplayer link
  server-side as a mirror of `bulkBuy.ts` (format, encoding, budget, product line — change both
  together; § MCP server), and likewise `get_card` — the MCP detail tool, so it projects the ids
  (`store_ids`, never on a search row) and rebuilds the card page's "Where to buy" links in
  `mcp/tools/card_detail/stores.rs` as a mirror of `buyLinks.ts` (a subset: TCGplayer +
  Cardmarket by product id with the name-search fallback, Card Kingdom and MTG Mate by name;
  `searchName`, the templates and `encodeURIComponent` verbatim — change both together). The EDHREC reference link slugs `searchName`'s answer, never the printing name — EDHREC
  files a split card under its combined name but every other multi-faced card under its **front
  face**, and a reversible printing's `Okaun // Okaun` would double. The deck shopping list has
  the same read — `GET /api/decks/{game}/needed/buy-list`, the **same `needed_rows` fold** as
  `…/needed` (never a second shortfall computation), shaped through `shared/buy_list.rs`'s
  `card_row_from_model` + `cap_rows` and rendered by the same `BuyListDialog` with a `source`
  plugged in. A precon's missing cards (`…/buildable/precons/{slug}/buy-list`) and a binder's
  **gaps to buy** (`GET /api/binders/{game}/{binder_id}/reservations/buy-list` — `gaps_to_buy`,
  § Binders: one row per reserved printing, its gap count as regular copies) are further folds
  on the same seam, `card_row_from_model` + `cap_rows`. A third store belongs in that registry; a
  third *reader* of the ids belongs on `CardDetail`; another shopping list belongs on that seam.
- **Every export is a file-download response through `handlers/shared/download.rs`**
  (`csv_download`/`text_download`) — don't re-roll the Content-Type + Content-Disposition
  pair. The **card-search `.txt` export** (`/api/games/{game}/cards/export` and its
  `.../sets/{code}/cards/export` sibling) is a *public catalog* read that must keep building
  its query from the listing's own builders (`catalog::cards::all_cards_query` /
  `catalog::sets::set_cards_query`) — a second query here means the file can silently
  disagree with the grid it was exported from. It is **uncapped and streamed**: rows drain
  through **one** SeaORM row stream into ~500-line chunks on a bounded channel, so peak
  memory is a chunk, not a result set — and it selects **only** the three columns a line
  needs, not all ~70 (that alone is 12x on a full-catalog drain). **Never hold a DB
  connection while awaiting the client:** SeaORM's row stream owns its `PoolConnection` for
  the stream's life and sea-orm pins SQLite (the default) to *one* connection, so streaming
  a single query to the client let one slow reader take the whole API down. Hence the
  two-phase drain — resolve ids in one query, then re-acquire per chunk — with the send
  happening outside any checked-out connection. Bounded channel *and* connection-free
  awaits; either alone is not enough. Don't give
  the response a size hint (that's what stops `conditional_request_layer` buffering the
  whole thing to compute an `ETag`), and don't turn a mid-stream failure into silence: it
  appends a `#`-comment marker **and** errors the transfer, so a short file is never
  mistaken for a whole one. Otherwise the body stays pure card lines so a paste is clean.
  That whole drain lives in **`handlers/shared/card_export.rs`**, shared with the
  **collection/wish-list card exports** (`/api/{collection,wishlist}/{game}/cards/export`,
  authed + no-store): those build from the twins' own listing builders through
  `resolve_holdings_list` + `narrow_export_statement`, and their `text` lines carry the
  **real held counts** — one line per non-empty finish, foil tagged ` *F*` (the grammar
  `collection_import::text_list` reads back) — where a catalog line is always `1 …`.
  A view served by a **different endpoint** than the one the export reuses must **hide**
  the button rather than hand back a file that isn't the rows on screen — that's why
  `SetView` gates on `!grouped`: `/drops` owns a `?drop=` filter the export can't express,
  and `/subtypes` parses the search's `unique:`/`order:` directives and then *discards*
  them, so a `q=unique:cards` grid shows every printing while the export would fold them.
  The holdings browse views gate the same way (`!grouped`), and additionally swap target
  per mode: held mode exports the holdings listing, show-ghosts mode *is* the catalog
  listing so it exports the public catalog search.

## Cards: foil folds, etched prices and the shared Card DTO

- **A foil-★ variant is one card with its base only when it *is* the same card.** Some
  printings are two Scryfall objects sharing a gameplay identity — nonfoil `sld` `1587` and
  foil `1587★` — and `scryfall::enrich_foil_variant_prices` already copies the star's foil
  price onto the base, so listing both is one card shown twice. But that pairing rule (shared
  with `collection_import::consolidate` and `m…023`) matches **1,627 pairs catalog-wide**, and
  two thirds are 7ed/8ed/9ed/dkm cards whose foil is **black-bordered** where the nonfoil
  is white: right for copying a price, wrong for hiding a row. So the display fold applies a
  strictly narrower test — `foil_variants::same_printed_card`: border, watermark, frame, frame
  effects, full-art, illustration, security stamp and **flavour text** all equal (a 10e premium
  foil prints flavour where its base prints reminder text — a printed difference `ft:` and
  `has:flavor` query directly), and `promo_types` equal except for foil-*treatment* tokens the
  star adds (`rainbowfoil`, `surgefoil`, …). ~500 pairs fold;
  every star a visitor could tell apart from its base keeps its tile, as do an orphan `…★`
  promo, an etched star, and a star whose base is itself foilable. **Never re-derive this in a
  query.** `refresh_foil_variant_folds` decides it once per sync tick into
  `cards.folded_onto_id`, and `handlers::catalog::catalog_cards` — the base query **every**
  card grid must build from — filters `IS NULL`; the correlated `EXISTS` this replaced became a
  *hashed* SubPlan on Postgres that seq-scanned the whole `cards` heap on every catalog page
  and its `COUNT(*)`. Five couplings. It is a **presentation** fold, so the star row stays and
  its Scryfall id keeps resolving by id (detail pages, holdings/deck/alert rows, provider
  imports) — which is why card-by-id lookups, sealed-product contents, the name autocomplete,
  the scan fingerprint index and the sitemap are exempt. The base's `finishes` must stay
  `nonfoil`-exactly (it's the load-bearing half of the pairing rule in all four homes), so
  `is:foil` **and every foil-treatment `is:` leaf** OR in `has_folded_foil_variant` rather than
  the base advertising anything. `DropTable::drop_for` re-tries a miss with a trailing `★` so a
  drop that lists only the star still claims the base. Every published set `card_count` —
  Scryfall's own set-object count, stored verbatim — has the folded rows subtracted through the
  one `FoldedSetCounts` seam, in all four of its readers (`sets::list_sets`, `sets::get_set`,
  the release calendar's nested set in `handlers::catalog::releases`, and the
  collection/wish-list/public tiles via `build_collection_sets`), **floored at zero**
  because a `card_sets` row lagging the cards it counts must publish a stale number, never a
  negative. And a new `cards` column that isn't provider data must be denied in **both** halves
  of `ingest::flush_cards` — the
  `update_columns` list *and* `upsert_changed_guard` — or every sync wipes it and mass-bumps
  `updated_at`, the cursor the price-alert narrowing reads.
- **`cards.oracle_id` is the top-level id, else the first face's** (issue #769,
  `scryfall::map::map_card`, the `face_stat` fallback `illustration_id` already used).
  Scryfall leaves the top-level `oracle_id` off every `reversible_card` printing (92 at the
  time of writing, mostly `sld`) and puts it on each face; without the fallback those rows were
  NULL and silently lost `/prints` siblings, rulings, combos, oracle tags (`otag:` never
  matched, `-otag:` always did), the cheapest-printing floor and every identity fold. With it a
  reversible printing is a **full member of its card's oracle group** — counted by
  `prints:`/`sets:`, folded by `unique:cards`, owned-as-the-card by the needed-cards list,
  suggestions and the "in your decks"/precon lookups, a valid printing swap target (and deck
  pricing's `cheapest`) — its `type_line`, `mana_cost` and `cmc` stay NULL top-level, so deck
  analysis's `CardFacts::from` reads them off the first stored face (`cmc` via the mana
  module's cost reader). Today both
  faces always share one id, so the first face is exact; a reversible pairing two different
  cards would join the **first** face's card (decided, like its art). Name-keyed folds are
  untouched: "Sol Ring // Sol Ring" is still its own row in the universal search's card leg,
  the deck analysis `fold_by_name` and the deck diff — `rules::answers_to` is what lets a
  `//`-name answer for its halves. The one exception is **legality**: the copy limit and the
  restricted count fold by `identity_key`, because being a member of the oracle group is what
  made the reversible printing a valid swap target and deck pricing's `cheapest` — so a deck
  can now hold it beside its plain printing, and a name-keyed count would let that deck run
  two copies of a singleton card unremarked (see § Decks). The name-keyed `fold_by_name`
  still counts such a deck's card twice in the bracket's Game Changer count and the roles'
  distinct card count (copies, and so the mana base's sums, are unaffected). For the bracket
  that is only reachable in a deck the copy limit already reports (it is Commander-only, so
  singleton); the roles read runs for every format and for none, so a 4-of or format-less
  deck holding both spellings shows the card twice there with no legality issue beside it —
  accepted, not fixed. The NULL-oracle branches (`prints`/`sets` fixed count 1,
  `unique:` own group, name-keyed `identity_key`) stay for rows that genuinely have no id
  anywhere. Stored rows heal on the next card bulk import — the first tick after the bulk
  file's `updated_at` moves (daily upstream); the column is in both halves of `flush_cards`, so
  a NULL → id change is a real write, no migration — and the oracle-keyed tables (tags,
  rulings, combos) join at read time and already hold every reversible card's id from its
  other printings, so nothing derived needs a rebuild.
- **Etched foil is a first-class *price*, not a holding** (issue #676). `PricesResponse.usd_etched`,
  `card_price_history.price_usd_etched` (`m..081`, snapshotted since, `NULL` before — no backfill,
  a past day's price isn't recoverable) and the `etched` alert finish all read `cards.price_usd_etched`,
  the column the Scryfall map has always written — so an etched alert is unpriced, never priced at
  the foil, when that column is `NULL`. But `collection_items` has no etched bucket: an etched copy is
  held and valued as **foil** until holding lots (#594), which is why the price tile carries that
  note and nothing in the valuation seams reads the etched price. USD only — Scryfall has no
  `eur_etched`; don't invent one. The alert finish vocabulary is `handlers::alerts::validate_finish`
  server-side and `web/src/lib/alertFinishes.ts` client-side, tests pinning both.
- **The shared `Card` DTO is not where per-printing detail goes.** `CardResponse` rides
  every listing (a catalog page is up to 200 rows, CDN/ETag-cached, and the deck/holdings
  payloads carry hundreds more), so print + collector columns — artist, flavour text,
  finishes, frame/border/stamp/promo types, Reserved List, produced mana, a Battle's
  defense, the EDHREC/Penny ranks — live on `CardDetailResponse` (ts `CardDetail`, issue
  #673), which `#[serde(flatten)]`s `Card` and is returned by the **single-card route
  alone**, so a client typed against `Card` keeps working. Each field is the column as
  stored — except that `finishes` + `promo_types` **union in a folded foil-★ star's**
  (`CardDetailResponse::with_folded_variants`, fed by a `folded_onto_id` probe in
  `get_card`): the base's stored `finishes` must stay `nonfoil`-exactly (the pairing rule),
  yet its page is the only page the folded star has and carries the star's foil price, so
  the stored column alone would say "Regular only" beside a foil price. A NULL provider
  boolean reads as `false`, a NULL comma-joined column as `[]`.

## Collection import

- A replace-mode import matching **zero** catalog cards is refused (wipe guard). Every
  collection import is **one-off** — there is no saved link and no re-sync (the
  `collection_sources` table and the incremental "smart" sync went with them, `m..072`),
  so an import always states its own provider, source, and mode.
  Moxfield **URL** import is deliberately disabled
  (`Provider::network_import_enabled()` is the switch; CSV is the supported path) —
  a 422 there is not a regression.
- **Not every `Provider` fetches.** Mythic Tools (issue #572) and ManaBox (issue #669) have
  no public API, so they're file/paste-only: `network_import_enabled()` is `false` and every
  fetch/link path gates on that before dispatching. Their collections arrive through
  `execute_file_import`, which backs **both** `/import/csv` (upload) and `/import/text`
  (paste) and **sniffs** the format from the content — Mythic Tools CSV (its `Amount` column
  is the fingerprint), ManaBox CSV (its `ManaBox ID` column), **both checked before
  Archidekt's Scryfall ID** because both exports carry one too (read as Archidekt, a ManaBox
  file was refused for spelling its finish column `Foil`, not `Finish`), then Archidekt CSV,
  Moxfield CSV, then a plain-text card list as the fallback. Mythic Tools and ManaBox are one
  parser (`csv_import::parse_id_or_pair_rows`, a `HybridShape` per app) — a fifth
  id-else-set+number export is a third `HybridShape`, not a third copy of the loop. Keep the
  text list *last* or a real CSV silently degrades into it. That line grammar lives in
  `collection_import::text_list` and is **shared with `deck_import::parser`** — extend the
  seam, don't fork a second dialect. A text line naming no printing resolves to the newest
  printing of that name
  (`reconcile::resolve_newest_printing_by_name`, also shared with deck import) — which must keep
  **excluding foil-`…★` variants**, or `4 Sol Ring` silently imports as four *foils* (the star
  shares its base's name and date, wins the id tie-break, and `consolidate` folds it on as foil).
  A line that *did* name a printing must stay unmatched when it doesn't resolve — never fall back
  to another art at another price. A Mythic Tools CSV must carry a `Finish` column (its export
  columns are user-selectable), same refusal Moxfield's `Foil` column gets — and ManaBox's
  `Foil` column too.
- **A preview never applies the plan** (issue #774, the MCP `preview: true` of
  `import_collection`'s pasted content and of `add_deck_to_collection` — § MCP server). Every
  reconcile takes a `collection_import::Apply` (`execute_file_import_in`, `merge_holdings`,
  `reconcile::reconcile_in`; the REST paths and `reconcile` pass `Write`): `Preview` runs every
  step up to the plan — parse and sniff, the ★ remap, id resolution, aggregation, the
  zero-match replace guard (still refused first) — and builds the summary from the plan alone,
  **never calling `apply_plan`**. The one write among those steps, the existing-★ fold the plan
  is computed against, runs with the current-counts read inside a short transaction of its own
  that is rolled back right after that read, so the plan sees the folded state and nothing
  sticks; it is the only transaction a preview opens. Nothing changed, so a preview bumps no
  analytics (`file_import_preview_for`; `add_rows_to_collection` bumps only on `Write`). A new
  write before the plan must run inside that rolled-back transaction on a preview, or the
  preview writes.

## Search and indexes

- **The universal search (`GET /api/games/{game}/search`, the homepage box) is a composition, not a sixth
  search.** Each leg reaches its surface through the seam that surface already exposes
  (`catalog::search_cards` over `card_name_search_query`, `catalog::search_sets` dressed through the set
  list's own `has_subtypes` + folded-count seams, `catalog::search_products`,
  `precons::search_precons` over the browse's own `filtered_query`, `catalog::keywords::search`), and all
  five answer the sealed/precon lists' name rule — every whitespace-separated word an order-independent,
  case-insensitive substring (`shared::every_word_matches[_with]`), prefix matches first
  (`starts_with_rank`) — **never the Scryfall grammar**, which would turn a colon in a card name into a
  422 for every group at once (the full grammar is one Enter away on the card listing). **The card leg
  widens that rule by one clause (issue #709):** a word the name lacks may name the printing's **set**
  instead — a whole set code (`cmr`) or part of a set name (`legends`; a code word keeps both, so
  `urza brothers war` still finds The Brothers' War's Urza though `war` is War of the Spark's
  code) — or, carrying a digit, be its
  **collector number within a set another word names** (`cmr 129`, how a checklist spells a
  printing; a word that is exactly a set code confines the number to **that set only** —
  `shared::WordSets::for_number` — so `tla 129` is Avatar #129, never an Ou*tla*ws #129, though
  "Outlaws" contains `tla`; beside a set-name word the number may sit in any set either names) — and, because the filter runs before the fold, the representative printing is then from
  that set (`sol ring cmr` answers the CMR Sol Ring; the SPA's `cardSublabel` names the set and number
  under the row exactly when a word matched by set, read off the same mirrored name rule). Three guards
  are load-bearing. **A term that is itself a set name gets the plain name rule**
  (`shared::term_names_a_set`: every word a substring of one set name, any length, or the term a
  code) — otherwise `bloomburrow`, or `oath of the gatewatch` through its too-short-to-resolve `of`,
  would answer a handful of arbitrary cards from the set, which is the sets group's question; past
  that gate no "at least one word in the name" clause is needed, since a row every word explains by
  set is exactly a term naming a set, and a set-and-number pair is meant. **Name-alone matches rank
  first** (`NameOrSetMatch::by_name_alone_rank`: a set word is any substring of a set name, so
  `sol ring` also admits a Lord of the *Rings* "Sol…" card — the widened rule may only ever *append*
  to what the plain name rule answers, never reorder it), then `leading_words_rank` (the prefix rank
  split by how many leading words the name starts with — a set word at the end of the term must not
  let the alphabet put "Parasol Ring" above "Sol Ring"); the other legs rank by `starts_with_rank`.
  And **the SQL is bounded and indexed**: the set half is resolved in Rust (`shared::set_codes_matching`
  over the `set_name_map` the handler already loads for the product/precon legs — a whole code at any
  length and then that code alone, a name substring only for a word that is no code and only from
  three characters, or `a`/`of` would name most of the catalog;
  words deduplicated; a word naming more than `MAX_SET_CODES_PER_WORD` sets names none) into bound
  `set_code IN (…)` lists the `(game, set_code)` index answers, and the number arm — at most
  `MAX_NUMBER_WORDS` digit words get one — compares the **raw** `collector_number` (as typed, lower,
  upper) *inside* that list so `m..024`'s composite seeks it; never a `LIKE` on `cards.set_name` (no
  index), a `LOWER(collector_number)` (no expression index — a heap recheck over every named set), or
  a subquery inside the `OR`, any of which takes the per-keystroke read onto the `cards` heap. Every
  list is bind parameters and the Postgres fold repeats the filter, so a unit test pins the worst
  term under both backends' limits, and the SQL-shape canaries in `handlers/catalog/tests.rs` pin the
  rest. The sets leg also answers the **whole term as a set code**, and dresses its rows through
  `sets::dress_set` (the seam the set list and the release calendar share) over the *bounded*
  `sets_with_subtypes_in` / `folded_counts_in_sets` forms, never the list's whole-game scans. The card leg folds
  **one row per name** through `fold_by_name_ranked` — on SQLite `fold_unique_by` (the engine behind
  `unique:cards`) then the ranking; on Postgres the fold's `MIN(id)` with the ranking's ORDER BY and the
  `LIMIT` **pushed into the grouped subquery** (and repeated outside), which is exact only because every
  rank key is a pure function of the `NOT NULL` `name` and the list ends in `name` (a new rank key must
  keep that, or the inner `LIMIT` keeps the wrong names; pinned row-for-row against the unpushed shape)
  — and spells its `LIKE` as `indexed_name_like` (rendered through `indexed_text_expr`), the exact
  expression Postgres's `idx_cards_name_trgm` is built on — a new per-keystroke
  name read must use that spelling or it seq-scans `cards`. `has_more` is one row of over-fetch, never a
  `COUNT(*)`. The response is **the same for every visitor** (public, CDN/ETag-cached, per-IP limited like
  the autocomplete): the signed-in user's decks join **client-side** in `composables/useUniversalSearch.ts`
  from the cached deck list, filtered by `lib/universalSearch.ts`'s mirror of that name rule — a per-user
  row must never ride the public read, and the deck query stays gated on a typed term so landing on the
  homepage fetches nothing per-user.
- **A search leaf that joins another table needs an index on *both* sides.** The catalog
  listing pairs a filter with `ORDER BY name, set_code, collector_number_int, id` + `LIMIT`,
  and Postgres will happily answer that by walking `idx_cards_game_name` in sort order,
  applying the filter per row, betting the page fills early. For a *selective* filter that
  bet loses and it walks the whole game partition: the `art:` leaf's semi-join
  (`scryfall::search::compile::tags`) was indexed on `card_art_tags` (`m..063`, `m..066`)
  but not on `cards`, and one page fetch took **86 s** in production (fixed by `m..068`,
  which measures it). Its twin, the `otag:` leaf, landed with both sides: `card_oracle_tags`
  `(game, tag_slug, oracle_id)` (`m..091`) and `cards (game, oracle_id)` (`m..009`'s
  `idx_cards_game_oracle_id`, already there). The planner only stops making that bet when it has a way to drive
  from the *other* side, so a new leaf that probes a second table lands with the matching
  `cards` index in the same change. Same shape one level down: `deck_cards` had no index
  leading with `section_id`, which is all `decks::facets` selects on (`m..069`).
  **A leaf on a `cards` expression has the mirror rule:** Postgres uses an expression index
  only while the query renders the identical expression, so the leaf and the index are built
  from **one seam** — `kw:` rides `m..078`'s trgm index on `array_member_expr` (drift canary in
  `search/tests.rs`), as `name:`/`t:`/`o:` ride `m..027`'s on `indexed_text_expr` (the migration
  iterates the compiler's `TRGM_INDEXED_TEXT_COLUMNS`; canary `text_leaves_render_the_trgm_indexed_expression`)
  — the `LIKE` forms on both backends and, **on Postgres, the `/regex/` form too**
  (`LOWER(COALESCE(col, '')) ~*`, only for those three columns; `ft:`/`a:`/`wm:` keep the bare
  `COALESCE(col, '') ~*`, SQLite keeps `REGEXP` unchanged) — never a second copy of the string.
  The seam keeps a *fresh* build in step; a deployed Postgres keeps the index it already built,
  so changing the expression needs a **new migration that drops and recreates the index** (the
  canary pins the literal so the change can't ship without one).
  **A covering index is only as good as the visibility map behind it:** `m..088`'s
  `cards (game, set_code, released_at, collector_number, id)` makes the release calendar's
  Secret Lair reads index-only (column order and the trailing `id` are load-bearing — see the
  migration), which on Postgres holds only because `cards` and `sealed_contents` are
  re-`VACUUM`ed after their writers (the ingest section's re-`VACUUM` rule).
  And a `Page`'s `total` is a second full pass over the filter: a surface that shows a handful
  of rows and never the count reads `/cards/preview` (`SearchGroup`, over-fetched `has_more`,
  no `COUNT(*)`) — the keyword glossary paid a 5 s scan per page for a number in a button label.
- **No search leaf or fold plans as a per-row subplan** — a correlated scalar subquery or
  aggregate (or an `EXISTS` Postgres cannot turn into a join) runs once per candidate row (prod:
  `prints>=20`/`sets>5` 75–95 s, `is:foil` 7–21 s, `unique:` up to 14 s). A correlated `EXISTS`
  that Postgres plans as a semi-join / anti-join or a hashed SubPlan is fine — `art:` and its
  twin `otag:` (one `compile::tags` leaf) are that shape and stay. The rewritten ones are uncorrelated, with the guards that
  keep each **total** (so `-`/`not:` stay exact, also over the holdings listings' LEFT JOIN of
  `cards`, where an orphaned holding is all-NULL): `prints`/`sets`/`papersets`
  (`compile::sets::sibling_count`) is `cards.oracle_id IN (SELECT c2.oracle_id … c2.game = ? AND
  c2.oracle_id IS NOT NULL GROUP BY c2.oracle_id HAVING <agg> <op> ?)` (the inner `IS NOT NULL`
  keeps a NULL out of the list), guarded `cards.oracle_id IS NOT NULL AND …` when neither fixed
  count satisfies the comparison, else wrapped as `CASE WHEN cards.id IS NULL THEN <0 op n> WHEN
  cards.oracle_id IS NULL THEN <1 op n> ELSE <the IN> END` — an orphaned holding counted **0**, a
  NULL-oracle card **1**, `TRUE`/`FALSE` literals decided in Rust (`holds`; no extra bind). They
  are **`CASE` branches, never `OR` arms** (Postgres pushes a `cards`-only disjunction below the
  holdings join: a small collection's `prints=1` flipped from pkey probes to a Seq Scan of
  `cards`), and the `CASE` is **only rendered when a branch is needed** (on the catalog it tipped
  `sort=set` deep pages of `prints>=20`/`sets>5` into a set-index walk, 4.4k → 97k buffers). A holdings listing still pays the grouped `IN` as a whole-game floor (~0.7k–2.3k
  buffers however small the collection). It rides `m..090`'s `(game, oracle_id, set_code)` index (the
  `sets` arm's `COUNT(DISTINCT set_code)` regressed 649 → 112k buffers without it; `m..009`'s
  `(game, oracle_id)` is kept — the `prints` arm and the printings lookups still choose it). The foil-★
  arm (`has_folded_foil_variant`) is `(cards.id IS NOT NULL AND cards.id IN (SELECT fv.folded_onto_id
  … fv.folded_onto_id IS NOT NULL …))`. The Postgres `unique:` fold (`fold_unique_by`) is
  `(cards.id IN (SELECT MIN(cards.id) … <filter> AND key IS NOT NULL GROUP BY key) OR key IS NULL)` —
  inside an `OR` the sublink is a hashed SubPlan, never the pkey-probe nested loop the `MIN(id)`
  semi-join planned (no statistics on `MIN(id)`); it still picks `MIN(id)` among the rows the filter
  kept, the outer query repeating the filter. Each rewrite is pinned against a verbatim copy of the
  shape it replaced (`handlers/catalog/rewrite_equivalence_tests.rs`, SQLite on every `cargo test`,
  Postgres in `integration_pg::search_rewrites_match_their_originals_on_pg`) — re-derive a leaf only
  by adding its old shape there.
- **Card listings page through one seam: the count never carries the ORDER BY, rows are fetched
  by id.** `list_cards`, `list_set_cards`, `/cards/preview` and the MCP `filter_cards` hand their
  fully built `Select<card::Entity>` to `handlers/shared/card_page.rs` — never
  `.paginate(..)`/`.all()` on it. The count is the query cut to `cards.id` with its ORDER BY
  cleared, still a `COUNT(*) FROM (…)` (SQLite's `unique:` fold is an outer `GROUP BY`; only the
  wrapper counts groups); the page is the id-only query with the full ORDER BY + LIMIT/OFFSET,
  then `WHERE id IN (…)` re-ordered in Rust (which also makes SQLite's arbitrary fold
  representative the row returned); count and ids run under `try_join!` (one statement each,
  no connection held across). SeaORM's `num_items()` wraps the whole sorted, ~70-column
  select, which Postgres cannot pull up — the unfiltered count walked the name index with a heap
  visit per row (111k buffers against a 23.7k-page heap). The `.txt` export still streams the
  very `Select` (the builders are unchanged). `m..089`'s `idx_cards_listing` — key
  `(game, name, set_code, collector_number_int, id)`, partial on `folded_onto_id IS NULL` —
  makes both statements index-only on Postgres through its `INCLUDE` list, which holds **the
  columns the common filters, sorts and both `unique:` folds read that are not rewritten
  wholesale every day (`illustration_id` in, for `art:`/`unique:art`; `security_stamp` traded
  out) — never a price and never `updated_at`** (daily price rewrites stay HOT-eligible; a
  price leaf reads the heap once per pass). `edhrec_rank` is the one deliberate exception: a
  provider column `flush_cards` upserts each tick, kept for `order:edhrec` (the MCP search
  default), so a row whose rank moved takes a non-HOT update — and is full (Postgres' 32-column cap, key included; a test pins it), so a column
  joins it only by trading one out (drop-and-recreate migration). The flip side: a leaf over
  `INCLUDE`d columns may use any expression of them and stay index-only, but one stray
  non-`INCLUDE` column puts the whole listing on the heap — the exact-artist leaf (`a=`) reads
  `artist` alone for that reason, never `artist_ids` (pinned by
  `artist_exact_reads_only_the_artist_column`);
  index-only rides `maintain_cards`' post-tick `VACUUM` (the ingest section's rule). SQLite has
  no `INCLUDE`: its copy is key-only plus a trailing `folded_onto_id` (its covering check needs
  the predicate's column), pinned by a planner canary.

## Market trends

- **Two date slices, never a per-row subplan.** `GET /api/games/{game}/trends`
  (`handlers::catalog::trends`) resolves each series (singles from `card_price_history`,
  sealed from `product_price_history`, each with its own dates) to ONE baseline date — the
  newest capture at or before the reference date minus the window, measured with
  `MoverWindowSel::lookback_days` (`handlers/shared/price_window.rs`, the collection movers'
  own offsets) — and compares two whole-day slices: `MAX(as_of_date)` seeks and one
  `(game, as_of_date)` range each on `m…050`'s `(game, as_of_date, id)` index, keyset-paged in
  id order into compact cent rows (`trends/load.rs`). No correlated per-item `LIMIT 1`, no
  full-history aggregate, no `GROUP BY` over the history table: the ranking and every
  aggregate are a merge-join of the two slices in Rust, in integer cents (`trends/rank.rs`,
  pure and unit-tested), and only the final top-N rows (25 per mover list, 10 sets each way)
  are hydrated. Memory stays at about two slices of 20-byte `(id, cents, cents)` rows plus the
  listed printings' 16-byte `(id, set, rarity, release day)` and 8 bytes per dated product.
- **The reference date is the latest *completely captured* day, never the raw newest date.**
  The daily capture (`catalog::capture_snapshots`) upserts a day in autocommitted 2000-row
  batches, so while the first capture of a new day runs, `MAX(as_of_date)` is a partial slice.
  Each table's capture that returns `Ok` stamps its date in `ingest_state`
  (`catalog/capture_state.rs`: `(game, card_price_capture | product_price_capture)`, the date in
  `source_updated_at`, monotonic), and the trends' reference date is the newest captured date
  **at or before that stamp** (`load::reference_date`) — so a request landing mid-capture never
  reads, memoises or lets the CDN cache a half-written day. No stamp (a fresh database,
  a deployment that hasn't captured since the stamp shipped) falls back to the raw `MAX`; the
  dummy seeder stamps the newest day it wrote, so a database that once captured live isn't
  pinned to its old stamp after a reseed. A **new writer of a day's history rows** must either write the day atomically (the
  TCGCSV backfill: one transaction per past day) or stamp it only once whole; pinned by
  `security_tests::market_trends::a_partially_captured_day_is_never_the_latest`.
- **Computed once per price epoch, never per request.** One computation per `(game, window)`
  serializes every `min_price` floor's body and is memoised in-process (`trends/cache.rs`,
  `AppState::market_trends`) under the game's analytics **price epoch** + `BODY_TTL` — every
  pass that writes prices or price history bumps that epoch when it finishes, so a new price
  writer that skips the bump serves stale trends for up to the TTL. The windows of one game
  share one **reference** per epoch (`trends/reference.rs`: both series' reference dates, the
  latest slices and the card metadata, read once and replaced — never accumulated — when the
  epoch moves), so each further window reads only its baseline date and slice; a body ages out
  `BODY_TTL` after its reference was read. The TTL stays as a backstop, not a fallback only for
  a degraded epoch: the in-process epoch moves only on the instance that ran the pass (a
  follower of a Redis-less multi-instance deploy never sees a bump), a failed Redis bump is
  only logged, and the backfill and foil enrichment move prices without a capture stamp. A
  degraded epoch keys on the TTL alone (never a per-request recompute). Misses are
  single-flight behind a per-game compute gate, which also serialises the reference's lazy
  fills (no lock of its own); memory is one body set per `(game, window)` plus one reference
  per registered game. The parameter space is closed — six fixed windows (`all_time` has no shared
  baseline → `422`) × four `min_price` floors (`1`/`5`/`20`/`100`, else `422`;
  `price_window::PCT_FLOORS_USD`, the one vocabulary the collection movers' `%` lists take too)
  — because it is the memo key and the CDN's.
- **Grids' fold, primary-finish aggregates.** The singles side is restricted to the listed
  printings of `catalog::catalog_cards` (a folded foil-★ variant never appears as its own
  mover, nor in any count); a mover is the finish (regular/foil) that moved most by its list's
  measure, priced at **both** dates (the collection movers' rule), while every aggregate —
  market index, breadth, rarity/price-tier buckets, sets — counts one **primary** finish
  (regular when compared at both dates, else foil). Etched takes no part. Zero change is not a
  mover; an item missing from either slice is not compared.
- **Two guards decide what is compared, both where a pair is formed** (`rank::rank_series`'s
  merge-join and its one `finishes` filter), so an excluded item or finish is absent from
  **everything** — mover lists, `market` (`priced` included), rarity/tier buckets and the sets
  up/down: (1) an item **released strictly after the window's baseline date** is skipped whole
  (its baseline price is preorder pricing) — a printing's own `cards.released_at`, else its
  set's `card_sets.released_at`; a product's `products.released_at`, else its set's; an unknown
  date is compared, a date equal to the baseline is compared, and the `day` fallback judges
  against its own (earlier) baseline; (2) an **implausible pair** — the lower price under
  `IMPLAUSIBLE_BELOW_CENTS` (10¢) and the higher ≥ `IMPLAUSIBLE_RATIO` (500)× it, either
  direction; a flat pair never — is dropped **per finish**, so the primary finish is regular
  when *comparable*, else foil, and a mover is chosen among the comparable finishes. The
  release dates ride the shared per-epoch reference (`trends/reference.rs`: a day number per
  listed printing in the card metadata, the dated products in their own lazily read
  `ReleaseDays`, the game's set dates read once per load as the fallback) — never a
  per-request or per-row query. Pinned by `rank.rs`'s unit tests and
  `security_tests::market_trends::pre_release_baselines_and_implausible_pairs_are_not_compared`.
- **Two figures per series: the compared `market` and the whole-market `total`.** `market`
  (and every bucket, breadth and set figure) sums only the pairs the window compares — priced
  on both dates, past both guards — so it is like-for-like and covers fewer items as the window
  lengthens (that is deliberate; it is what keeps its percent honest). `total` (`MarketTotal`
  `{ as_of, priced, total_usd }`) is every item priced on the series' **latest completely
  captured date** (the reference date, so its `as_of` is `latest` — never the window's `as_of`,
  which the `day` fallback moves back), one copy each at regular-else-foil, singles over the
  same listed `CardMeta` membership (no folded ★); no pair, so neither guard applies. It is
  summed once per epoch from the shared reference (`Reference::total` →
  `rank::total_value`, a `OnceCell` per series), so it is identical for every window,
  `min_price` and visitor, present on a baseline-less window (which now reads the latest slice
  and, for singles, the card metadata) and `{ as_of: null, priced: 0, total_usd: "0.00" }` with
  no history. Pinned by `rank.rs`'s `the_total_*` tests and
  `security_tests::market_trends::the_total_market_value_is_the_same_for_every_window`.
- **The same answer for every visitor:** public catalog cache group (CDN + `ETag`), per-IP
  `PublicCatalog` limited; an empty or too-short history is a well-formed `200` (`baseline:
  null`, empty lists), never a `404`/`500`. Not an MCP tool.

Rationale: [`tradeoffs.md` § Market trends](./tradeoffs.md#market-trends).

## Set stats

- **One definition of a set's printings and of their value.** `GET
  /api/games/{game}/sets/{code}/stats` (`handlers::catalog::set_stats`) reads the set's rows
  through `handlers::collection::set_grid_query` — the grid rows the collection's "missing from
  this set" and the binder set import start from, so a folded foil-★ is never a printing of its
  own — and values each at `shared::valuation::cheapest_single_cents` (the lower of regular and
  foil; etched ignored; unpriced **counted, never $0**). Its `cost.total_usd` / `priced` /
  `unpriced` therefore equal what `missing_totals_by_set` reports for a collection holding none
  of the set (pinned by `security_tests/set_stats.rs`). Never a second printing or value rule.
- **One narrow query, then a pure fold.** One bounded SeaORM read of a single set's grid rows,
  narrowed to the columns the fold reads (`set_stats/load.rs`), then everything in Rust
  (`set_stats/fold.rs`, unit-tested) — no per-row subplan, no raw SQL. Per request, no memo:
  one set is bounded (the largest are a few thousand printings) and the public catalog CDN
  group shields the origin.
- **Every figure names its denominator.** Colour, curve, type, keywords and new-vs-reprint count
  **distinct cards** (folded by `decks::identity_key` — `oracle_id`, else the name); rarity,
  artists and cost count **printings**. Colour is identity with every land in a `land` bucket
  (a partition of the cards); each card's facts come from the lowest-id printing carrying
  each one, else the first stored face (`CardFacts::of` — a `reversible_card` printing stores
  its type line and mana value per face only, and must never stand for the card); the curve
  leaves out lands, the non-cast layouts (tokens, emblems, art cards, planes/schemes/vanguards)
  and never-cast front types (`NON_CAST_TYPES`: Conspiracy, Attraction, Contraption, Stickers,
  Dungeon, Plane, Phenomenon, Scheme, Vanguard) and a NULL mana value; the average leaves out
  a mana value above 16 (an Un-card joke — still `7+` on the curve); a null reprint flag is
  `unknown`, never new; a joint artist credit splits only with one artist id per name. A stat
  the data can't support is empty or `null` (no curve, no cost, no reprint split), and the SPA
  hides that section (`lib/setStats.ts` `statSections`) rather than draw a blank.
- **The same for every visitor.** Public, in the public catalog cache group (`PUBLIC_CATALOG_CACHE`
  + `ETag`), no auth read, catalog data only — the set page's owned/wanted counts stay their own
  authed reads, never on this payload. `SetResponse` (which MCP `get_set` rides) is untouched;
  there is no MCP tool for it.

Rationale: [`tradeoffs.md` § Set stats](./tradeoffs.md#set-stats).

## Catalog statistics (almanac)

- **One eligibility seam.** `GET /api/games/{game}/stats/{timeline,records,color-pie,function-tags}`
  (`handlers::catalog::almanac`) count only what `almanac/eligibility.rs` `classify` admits —
  a listed row (read through `catalog_cards`, so no folded foil-★), paper (printing and set),
  English, a game-card layout (`EXCLUDED_LAYOUTS`), a counted set type (`EXCLUDED_SET_TYPES`),
  dated (own date, else the set's) and released by `as_of` — and every figure reads that one
  verdict; set releases use its twin `set_release`. A new rule goes there (and into
  `AlmanacExcluded`, so the payload says what it cut), never into one figure. Joke sets
  (`DESIGN_EXCLUDED_SET_TYPES`) count as printings only — never a card's design, a record or a
  colour-pie entry.
- **Two units, never mixed.** A *printing* counts in its own release year; a *card* (an
  `oracle_id`, a printing without one its own card) once, in the year of its **first** counted
  printing, its design facts read off its newest (non-`★`) counted printing (`almanac/fold.rs`)
  — so a reprint never dilutes a later year. Lands are out of the mana value, colour and
  colour-pie figures (counted in `lands`); an average over nothing is `null`, never `0`.
- **No clock beyond stored dates.** `as_of` is the card sync's `ingest_state` finish time (the
  `default_cards` row), never `now()`: future-dated printings and the `partial_year` are judged
  against it, so the bodies are a pure function of the database and stable for the CDN and
  `ETag`.
- **Computed once per catalog epoch, never per request.** One keyset-paged pass over the listed
  printings (selected columns only, each page folded and dropped — rules text never
  accumulates), a grouped rulings count, one grouped `walk_by_tag` walk (a row per tag) on `card_oracle_tags`'
  `(game, tag_slug, oracle_id)` index — no SQL join, no per-row subplan, no `.paginate()` —
  then pure folds in Rust; only record holders are hydrated. All four bodies come out of that
  one computation, memoised per game (`almanac/cache.rs`, `AppState::almanac`) under the
  game's price epoch + `BODY_TTL`, single-flight per game; an error is never memoised. **Every
  writer of an input (cards, sets, rulings, tags, the ingest stamp) bumps that epoch when it
  finishes**: the sync tick (after all its datasets), the dummy seed
  (`tasks::seed_dummy_catalog` — it runs after `/api/ready` answers, so a read can land
  mid-seed) and the no-sync boot's derived passes (after the foil fold). A new catalog writer
  that skips the bump serves a stale almanac for up to the TTL.
- **Function tags: the whole vocabulary, read through the tag engine's seam.**
  `stats/function-tags` reads every `card_oracle_tags` mapping through
  `scryfall::tags::walk_by_tag::<OracleTags>` (the engine's one whole-mapping read, never a
  second listing core), keeping only targets whose oracle id is a counted card as interned
  `(tag, card)` ids — no strings retained — and counts there; the colour pie's curated tags
  are filled off that same walk (no per-slug reads):
  lands **included** (unlike the colour pie), rarity = the card's first counted printing's,
  card type = the front face's.
- **Unknown is not zero.** No oracle tags imported → the colour pie and the function-tag
  stats answer `available: false`
  (a `200`, no tags); a record with nothing to rank (no rulings imported …) is listed in
  `unavailable`, never a row of zeros; a curated tag the data lacks is in `missing_tags`.
- **The same answer for every visitor:** public catalog cache group (CDN + `ETag`), per-IP
  `PublicCatalog` limited, no query parameters. Not an MCP tool.

Rationale: [`tradeoffs.md` § Catalog statistics (almanac)](./tradeoffs.md#catalog-statistics-almanac).

## Reprint statistics

- **One printing definition** (`handlers::catalog::reprints`, `fold::is_printing`): a row of
  `catalog_cards` (a folded foil-★ variant is never its own printing) that is not `digital`,
  not `oversized`, not a `token`/`double_faced_token`/`emblem`/`art_series` layout and not in a
  `token`/`memorabilia`/`minigame` set; promos and other-language-only printings count. A card is
  an `oracle_id`; a row without one is its own sole printing. Basic lands
  (`decks::is_basic_land_type_line`) are ranked apart in `basic_lands` and in no other list or
  total. Pinned by `fold.rs`'s unit tests and `security_tests::reprint_stats`.
- **Prices are the cheaper of regular and foil, unpriced is never $0**: a printing's price is
  `fold::printing_cents` (etched ignored; a missing or non-positive price = unpriced), USD in
  integer cents; a card's cheapest is its cheapest *priced* printing; the Reserved List total
  sums priced cards and reports `unpriced` apart; a gap needs two printings priced apart (a
  gap above zero, so one printing is never listed against itself) and drops a sub-10¢ low
  facing a high ≥ 500× it (the trends' constants), counted in `implausible`.
- **Computed once per price epoch, never per request**: one keyset-paged pass over the game's
  `catalog_cards`, grouped in Rust (no `GROUP BY`, no correlated subquery), the body memoised
  per game under the analytics price epoch + `BODY_TTL`, single-flight (`reprints/cache.rs`,
  `AppState::reprint_stats`). Public catalog cache group, no params, the same for every visitor;
  not an MCP tool.

Rationale: [`tradeoffs.md` § Reprint statistics](./tradeoffs.md#reprint-statistics).
## Commander landscape

- **"Can be a commander" is the deck rules' answer, never a second guess.**
  `GET /api/games/{game}/stats/commander` (`handlers::catalog::commander_stats`) counts a card
  when `decks::can_lead_commander_deck` — a thin `pub(crate)` wrapper over `rules::can_lead`
  for the `commander` zone, the very check the deck legality verdict applies — accepts it on
  `CardFacts::from` its row. No type-line guess, no curated list, no fork: a rules change (a new
  way to lead) moves the deck verdict and these counts together. The SQL in front of it
  (`commander_stats/load.rs` `could_lead`) is a **sound prefilter** only: it may let through
  rows the predicate rejects, never drop one it accepts — every `can_lead` arm needs
  `legendary` or `background` on the front type line or "can be your commander" in the text, so
  the filter is those words in the stored type line / rules text (the trigram-indexed
  `LOWER(COALESCE(col, ''))` spelling), the phrase in `card_faces` when the top-level text is
  NULL, or a NULL top-level type line. A new `can_lead` arm that needs none of those words must
  widen `could_lead` in the same change (pinned by
  `security_tests::commander_stats::one_count_per_card_by_the_deck_rules_and_commander_legality`).
- **Commander legality gates the count, and what it excludes is said.** A counted commander is
  one whose `commander` legality (`decks::status_of`) is `legal` (`restricted` alike); an
  eligible card that is `banned`, `not_legal` (tokens, Alchemy rebalances, art cards) or carries
  no legality datum is only `banned` / `not_legal` / `unknown_legality` — never in a bucket, a
  year or a popularity list — and the SPA prints those counts under the tiles.
- **One count per card.** Printings fold by `decks::identity_key` (`oracle_id`, else the name;
  a reversible printing already shares its card's oracle id since ingest) over the listed
  printings (`catalog_cards`, so a folded foil-★ variant never counts or dates anything). A card
  is a commander when **any** printing is eligible; its year is its earliest printing's (the
  printing's `released_at`, else its set's), its rank the best any printing carries, its link
  the newest non-reversible printing (smallest external id on a tie).
- **All 32 identities, one order, every time.** Every identity list on the wire (commanders and
  combos) holds all 32 colour identities in `identity.rs`'s order — colourless, then by colour
  count, then WUBRG — so a zero is a finding, not a missing row; `sum(by_year) + undated = count`
  per identity, `by_year` aligned with the contiguous `years`.
- **Unavailable is never zero.** EDHREC ranks (`ranked_available`), the Game Changers flag
  (`game_changers.available`) and the combo tables (`combos.available`, the shared
  `combo_data_available` probe) each say whether the dataset is loaded at all; an unloaded one
  answers empty lists and zero counts that the SPA replaces with "isn't loaded on this server"
  — the combo readers' NULL ≠ `[]` stance. The popularity wording is the deck suggestions':
  EDHREC's **global** rank, not strength or synergy.
- **Computed once per epoch, never per request; the same for every visitor.** One body per game
  in `AppState::commander_stats` (`commander_stats/cache.rs`, a configuration of the shared
  `handlers/shared/epoch_memo.rs`), keyed on the game's analytics **price epoch** — bumped at
  the end of every sync tick, which is what rewrites the card rows and imports the combos —
  with the `BODY_TTL` backstop (a follower's epoch never moves; a degraded epoch keys on the
  TTL alone), single-flight per game, errors never memoised. The reads are bounded: the keyset-paged prefiltered scan (each
  narrow row cut to a compact `Printing` as its page arrives) — a **primary-key walk**: its game
  equality is spelled `Dialect::rowid_scan_game_eq` (`+cards.game = ?` on SQLite), because an
  indexable equality makes SQLite (no `sqlite_stat1`) pick the `(game, …)` index and re-sort the
  whole game in a temp B-tree on every page; its rows stay exactly `catalog_cards`' (both pinned
  by `commander_stats::load::scan_plan_tests`), two `IS NOT NULL LIMIT 1` probes,
  the flagged Game Changers — both selecting only `decks::FACTS_COLUMNS` plus what the fold
  reads, never the wide row, and judged through the one `CardFacts::from_columns` seam the
  deck analysis uses (a second constructor would let the landscape and the deck rules
  disagree) — **one** `GROUP BY` over `combos (game)` (identity × bracket tag × commander
  legality, folded in Rust into the totals and both breakdowns), and a **count-only** per-card
  group over `combo_pieces` (an index-only walk of `idx_combo_pieces_game_oracle_id`; adding
  `name` to that aggregate puts it back on the heap). Names (`MIN(name)`) are read only for
  the cards at or above the top list's cut-off count, ties included, so `top_cards`' order is
  unchanged — all pinned against the original query shapes by
  `commander_stats/load_equivalence_tests.rs`. No parameters; public catalog cache group
  (CDN + `ETag`), per-IP `PublicCatalog` limited. Not an MCP tool.

Rationale: [`tradeoffs.md` § Commander landscape](./tradeoffs.md#commander-landscape).

## Artist and art-tag statistics

- **Off the grids' fold, keyed by split name.** `GET /api/games/{game}/stats/artists`
  (`handlers::catalog::artist_stats`) counts the listed printings of `catalog_cards` only (a
  folded foil-★ variant is never a printing, year or artwork of its own). A credit is split on
  ` & ` / ` // ` (`aggregate::split_credit`) and each co-artist is credited with the **whole**
  printing; artists are keyed by the case-folded name, never paired with `cards.artist_ids`
  (opaque, unordered, not reliably pairable). The ids' **count** only gates the ` & ` split:
  a printing recording exactly one artist id is one artist whose name holds the ampersand
  (`"Greg & Tim Hildebrandt"` — kept whole, not a multi-artist printing); two or more ids, or
  none recorded (absent/empty), split; ` // ` (faces) always splits, repeats folding away.
  An artwork is an `illustration_id` — a reprint of the same painting is one artwork; a
  printing without one counts as a printing only. On a **double-sided** layout
  (`aggregate::front_face_artwork`: `transform`, `modal_dfc`, `reversible_card`,
  `double_faced_token`, `art_series` — no top-level `illustration_id` upstream, so
  `map_card` stores that of the first face that has one, `face_stat`) the stored artwork is credited to the credit's
  **first** artist only (Scryfall joins the faces' artists in face order); a back-face artist
  keeps the printing, not that artwork. Every other layout's one artwork goes to every
  co-artist. A back face's own painting isn't stored, so it is no one's artwork (pinned by
  `a_double_sided_printings_front_artwork_is_the_front_artists_alone`). Known gap: a front
  face with no `illustration_id` would store the back face's artwork and hand it to the
  front artist (none exists upstream). The leaderboard's
  artist link (like the set stats' and the card page's) is the card search's **exact-artist
  leaf**, `a="<name>"` (`scryfall::search::compile::artist`; written by `setExactArtist` in
  `web/src/lib/searchBuilder.ts`): the printings whose credit, cut at ` & ` / ` // `,
  holds the name as a whole run of parts — so it lists exactly the printings the row counts
  (`Kev` never finds `Kev Walker`, `Ann Lee` never `Joann Lee`; a co-credit is found by each
  of its artists), pinned by `the_artist_link_lists_exactly_the_rows_printings`. **One
  deliberate gap:** the leaf reads the credit string only, never `artist_ids` (`artist` rides
  `idx_cards_listing`'s `INCLUDE`, full at Postgres' 32-column cap; `artist_ids` doesn't, so
  reading it would take every `a=` listing onto the heap), so the ` & ` inside a one-id duo
  is a separator to it — `a="Tim Hildebrandt"` would also list `"Greg & Tim Hildebrandt"`'s
  printings, which the duo's row (not Tim's) counts. The duo's own link finds them exactly.
  A change to `split_credit` must keep every name it yields a whole run of the credit, or
  the link stops finding that row's printings (`scryfall::search::artist_exact_tests`).
- **Bounded reads, folded in Rust, once per catalog epoch.** One `catalog_cards` keyset walk
  by id and one walk of `card_art_tags` through `scryfall::tags::walk_by_tag` (one row per
  tag along the unique `(game, tag_slug, illustration_id)` index — see the ingest section's
  tag-engine rule; targets mapped straight to artwork indexes), no per-row subplan; the folds
  (`aggregate.rs`, `tags.rs`) are pure and unit-tested. Memoised per game (`cache.rs`,
  `AppState::artist_stats`), single-flight, keyed on the game's `default_cards` + `art_tags`
  `ingest_state` rows (status, version, finish time — read per request, a two-row point read)
  **plus a fingerprint of the game's foil-★ folds** (`COUNT(id)`, `SUM(id)`,
  `SUM(folded_onto_id)` over `folded_onto_id IS NOT NULL` — `m..076`'s partial index, the
  ~500 folded rows, never the table), because the real tick records `default_cards` complete
  inside `scryfall::refresh` *before* `refresh_foil_variant_folds` runs; a 6 h TTL is the
  backstop for what moves neither (a reseed); every `sort`'s body comes from the one pass. `sort` is a closed set
  (`printings`/`illustrations`, else `422`) because it is the memo and CDN key. Public catalog
  cache group, the same for every visitor; not an MCP tool.
- **Tags absent is `null`, never zero.** No `art_tags` metadata for the game (the Tagger
  ingest hasn't run) → `art_tags`, every `tagged_artworks` and `signature_tags` are `null`,
  and the SPA says the data isn't loaded. Every share is over **tagged** artworks (Tagger
  coverage is incomplete). The mapping is hierarchy-expanded, so `common` sets aside as
  `broad` any tag another of the 300 most-used tags nests wholly inside (equal sets: the
  bigger ingest `taggings_count` is the ancestor). Signature tags are lift over the catalog
  with floors (`MIN_ARTIST_ARTWORKS` 10 tagged artworks, `MIN_SUPPORT` 3, `MIN_LIFT` 1.5),
  ranked `c·ln(lift)`, a tag covering exactly the artworks of a stronger kept one skipped;
  below the artist floor it is `null`, nothing clearing is `[]`.

## Comprehensive Rules

- **The vendored file is Wizards' text, byte-for-byte.**
  `api/src/catalog/rules/mtg/comprehensive-rules.txt` keeps the publisher's BOM and CRLF
  line endings — the sibling `.gitattributes` keeps it out of git's normalisation — and is
  **never hand-edited**: it is replaced only by `scripts/update-comprehensive-rules.sh`, plus
  the bump of `VENDORED_EFFECTIVE_DATE` in `catalog/rules/mtg.rs` (the one date pin every
  Rust test reads, checked against the file's own "effective as of" line) and `cargo test`,
  whose whole-file structural tests are what notice a shape the never-failing parser would
  silently mis-read (`docs/operations.md` § Updating the Comprehensive Rules).
- **One seam reads it: `catalog::rules`.** `Rulebook::lookup` / `search` / `contents` (and
  `keyword_rule`) over the one parse — no second parser or matcher. The REST routes
  (`handlers::catalog::rules`), the MCP `search_rules` tool and the keyword glossary's `rule`
  link all ride it, so a change to the match or the ranking (word starts, the two-way plural
  fold, the heading/term tiers) is made once, in `catalog/rules/search.rs`.
- **Every rules surface carries `effective_date` and `source`** — REST `RulesResponse` and
  `RuleLookup`, the SPA's rules pages, MCP `search_rules` — because the text is Wizards' and
  a citation needs its date.
- **Lookups stay bounded.** A rule inlines its whole subtree only while the descendants'
  text is ≤ 32 KiB (`lookup::FULL_SUBTREE_MAX_BYTES`), otherwise — and for a section always —
  its direct children; a test walks every number in the vendored file and pins each
  serialized lookup under 64 KiB. MCP spends a per-call byte budget on top (§ MCP server).
- **The same answer for every visitor:** static data in the public catalog cache group
  (CDN/`ETag`), per-IP limited — nothing on these routes reads the caller.

Rationale: [`tradeoffs.md` § Comprehensive Rules](./tradeoffs.md#comprehensive-rules-issue-761).

## SPA documents, SEO and sitemaps

- **One handler serves every page document: `handlers::spa::serve_document`.** It is wired
  only when `AppState::spa` (`SpaDocuments::from_config`) is `Some` — `WEB_ROOT` (the combined
  image: `ServeDir` with `append_index_html_on_directories(false)` answers real files, so `/`
  reaches the handler too, and falls back to it) or `WEB_SHELL_URL` (split deploys: the handler
  is the whole fallback and Caddy forwards only documents to it). Neither set = no fallback, and
  the `unmatched` group's `no-store` 404 stands (`spa_html::without_spa_serving_unmatched_paths_stay_the_routers_404`); the `/api/{*rest}` and
  `/.well-known/…` catch-alls stay ahead of it (§ OAuth authorization server). It is a
  fallback service, never a `.route`, so it has no OpenAPI entry. `GET`/`HEAD` only — anything
  else is the handler's `405` (`Allow: GET, HEAD`, with the marker), real files included: the
  `ServeDir` is built with `call_fallback_on_method_not_allowed(true)`, or it would answer its
  own bare `405` (pinned by `spa_html`'s `assert_method_not_allowed`, both modes). The answers, decided in `handler.rs`:
  - a covered catalog URL that resolves → `200`, the shell with the page's head + summary;
  - any other SPA route (`Page::ShellOnly`), and the rules contents with a non-blank `?q=` →
    `200`, the shell exactly as built;
  - a path no SPA route matches (longer than `MAX_PATH_BYTES` 512 or `MAX_SEGMENTS` 8
    included), or a covered URL naming nothing (unknown game, card/product id, set code, a
    sealed set no product holds, precon slug, keyword slug, rulebook or rule) → `404`, the
    shell plus one managed `noindex, nofollow` robots tag (`render_not_found` — the SPA still
    renders its not-found view), `no-store`;
  - an unmatched path whose last segment looks like a file (`looks_like_file`: an extension of
    1–16 alphanumerics) → a plain-text `404` — never HTML for a missing asset;
  - no shell loadable at all → `503`, plain text, `no-store`, **without** the marker.
  A `200` is `public, no-cache` (`DOCUMENT_CACHE`) with a weak `ETag` over the rendered bytes
  (a matching `If-None-Match` → bodyless `304`); every other status is `no-store`. Every
  answer but the `503` carries `X-Tcglense-Document: 1` (`DOCUMENT_MARKER`).
- **A document is a pure function of the URL.** The path, plus `?q=` for the rules contents
  (`load::searching`), and nothing else: the one request header read is `If-None-Match` —
  never `Cookie`, `Authorization` or `Host` — and every absolute URL (canonical, `og:url`,
  `og:image`, JSON-LD ids) is built from `PUBLIC_SITE_URL` (`structured::absolute_url`; the SPA's
  `lib/siteUrl.ts` uses the same value, from `/api/config`'s `public_site_url`, so the head it
  re-renders agrees — and every share / invite link goes through that seam, never
  `window.location.origin`, which is not a web address inside a packaged app). That
  is what makes the shared-cacheable `public, no-cache` honest and lets Caddy strip
  credentials upstream; pinned by `spa_html::the_document_ignores_host_cookies_and_authorization`.
  Never add anything per-viewer to a document (a signed-in flag, a currency, a price in the
  browser's locale).
- **Fail open, bounded — never a `5xx` for a renderable page.** A covered render first takes
  one of the render permits, waiting its turn **inside** the timeout (a small pool must queue a
  concurrent crawler for the milliseconds a render takes, not hand it the generic shell; a
  request still queued at the deadline never touches the DB) — `handler::render_permits`: half the live DB pool (`db::pool_max_connections`, read
  when `SpaDocuments` is built), at least 1, at most `MAX_CONCURRENT_RENDERS` (16); so 5 on the
  default Postgres pool of 10 (`DB_MAX_CONNECTIONS`), 1 on SQLite's single connection, so a
  render burst never holds more than half the pool — the wait and the reads share one `RENDER_TIMEOUT` (3 s); a
  timeout or any `Err` is the plain shell with a `200` and a `warn`. Only a **definite** not-found is a `404`:
  `AppError::NotFound` from the core (`load::found`), an unknown game (`catalog::find`), or a
  miss in an in-memory table (glossary slug after `keywords::slugify`, rulebook, rule). The
  reads are the REST/MCP cores — `load_card` + `card_detail`, `load_set` + `set_detail`,
  `load_product` + `product_components` + `product_response` (dressed from the one
  `shared::set_name` `(game, code)` lookup, not a second whole-table `set_name_map`),
  `precon_detail`, and for a sealed set one product probe + `set_name`, the URL's code
  lowercased first (as `load_set` and the listing's `?set=`; the client's facet match and
  canonical lowercase it too) — and the
  in-memory keyword/rules tables, each a bounded lookup by the URL's own key; a new covered
  page keeps to that (no listing, search or per-user read in a document). Documents are **not**
  per-IP rate limited (no `ratelimit::rate_limit` on the fallback); the render cap and the
  timeout are what protect the DB — keep them if a document ever gains a read.
- **`handlers/spa/routes.rs` `ROUTES` mirrors `web/src/router/index.ts`.** Every `path:` in the
  router's `routes: [ … ]` (minus the catch-all) has one row — a covered `Page` kind or
  `Page::ShellOnly` — and `the_route_table_mirrors_the_spa_router` parses the router file and
  fails on any difference (a new SPA route would otherwise be a server `404`, a removed one a
  `200` for a dead URL); it also refuses a router that starts using `children:`, `alias:` or
  `redirect:`, or any `path:` whose value isn't a plain string literal (a template literal, a
  constant), until the parser and `ROUTES` learn them. Matching is vue-router's defaults
  (`:param` = one non-empty segment, percent-decoded; static segments case-insensitive; one
  optional trailing slash; the earliest static segment wins — `/sealed/:game/products` over
  `/sealed/:game/:id`).
- **The head wording is one definition in two languages, pinned by one golden fixture.**
  `web/src/lib/pageMeta.ts` (one pure function per covered page, over `structuredData.ts` and
  `seo.ts`'s `SITE_NAME` / `SITE_DESCRIPTION` / `DEFAULT_OG_IMAGE`) is the source; `pages.rs` +
  `structured.rs` are its line-by-line Rust port, over `text.rs` (JavaScript string semantics:
  UTF-16 `.length`/`.slice`, ECMAScript `\s`, `toLocaleString('en-US')`/`toFixed(2)`) and
  `wire.rs` (`Deserialize` views read back from the DTOs' **wire JSON** — a renamed wire field
  fails to deserialise and the page falls back to the plain shell, never a silent `None`).
  `web/src/lib/__tests__/fixtures/page-meta-golden.json` is read by both
  `pageMeta.golden.spec.ts` and
  `spa::golden_tests::page_meta_matches_the_shared_golden_fixture` (the Rust half skips the client-only cases:
  absent data / a 404, a rules game with no rulebook). Changing wording: change the TS, run
  `UPDATE_PAGE_META_GOLDEN=1 npx vitest run pageMeta.golden` (in `web/`), review the fixture
  diff, then port to Rust until `cargo test spa::` passes. `pages.rs` `PRODUCT_TYPE_LABELS`
  mirrors `lib/productType.ts` (`product_type_labels_mirror_the_spa`). A covered view builds
  its head only through `usePageMeta(pageMetaOptions(() => xPageMeta(…)))`, never inline
  options, and passes `noindex` when its entity fetch 404s (`isNotFound`: an `ApiError` 404
  only — a `5xx`/offline says nothing about the URL) — or, for the glossary index and release
  calendar, when the loaded games registry lacks the game (`useUnknownGame`) — so the client
  agrees with the server's `404`; every such soft-404 head drops the canonical (and JSON-LD). SEO price copy is en-US (`structuredData.ts` `seoUsd`), never the browser-locale
  `formatUsd`. A new public, indexable view adds its wording to `pageMeta.ts`, a `Page` kind +
  loader in `load.rs`, and fixture cases; until then it is `ShellOnly`.
- **The head is replaced, never duplicated; the client adopts it.** `template.rs` cuts the
  shell's baseline `<title>`, description and every `og:*`/`twitter:*` (`OWNED_META`, plus any
  robots/canonical/JSON-LD a build adds) and writes the page's full set where the `<title>`
  was, everything else byte for byte. Per-page optional tags (robots, canonical, `og:url`,
  JSON-LD) carry `data-managed="seo"`; `seo.ts`'s helpers update the first match in place,
  remove any further copies, and remove only managed tags when clearing. So `web/index.html`'s
  SEO tags stay plain `<meta>`/`<title>` in `<head>` — the scan finds them by name/property;
  a shell whose head or `<div id="app">` it can't find is served unmodified (a `warn`, never
  an error). Every interpolated string goes through `escape::html` (element text and either
  quote of attribute) and the JSON-LD through `escape::json_for_script` (no `</script`, `<!--`,
  U+2028/9); `spa_html` seeds hostile catalog names into every context.
- **The summary lives inside `<div id="app">` and is replaced on mount.** A heading, a
  paragraph or two and ≤ 20 links (`summary::MAX_ITEMS`), escaped, styled only with utility
  classes the SPA's own views already use — they must exist in the built CSS (unpinned: keep
  them to classes some view uses) — and never an inline `style` (CSP). `main.ts` stays a plain
  `createApp(App).mount('#app')`, never `createSSRApp`/hydration (`mountReplacesSummary.spec.ts`).
  Server-only: no client twin.
- **The shell source** (`shell.rs`, `ShellSource`): `<WEB_ROOT>/index.html` on disk, else
  `WEB_SHELL_URL` over HTTP; kept 5 s (`SHELL_TTL`) then revalidated (mtime, or a conditional
  GET), single-flight and stale-while-revalidate (once the TTL is up, the one request that
  wins the refresh lock by `try_lock` revalidates while every other request gets the cached
  copy at once; only with nothing cached do requests wait on the load — pinned by
  `a_stale_shell_is_served_at_once_while_another_request_revalidates`), stale-on-error (a
  failed refresh keeps the last good copy), 2 s
  backoff after a failure with nothing cached, a 3 s per-request timeout on the shared
  `state.http` (the client has no overall timeout, by design), a 1 MiB cap, and fetched
  **before** any catalog read, so it never holds a DB connection. `WEB_SHELL_URL` is
  validated at boot (absolute `http(s)`, a host, no credentials — else startup panics) and
  ignored, with a warning, when `WEB_ROOT` is set.
- **Split deploys: the marker is the contract.** `deploy/web.Caddyfile` and `deploy/Caddyfile`
  send `/` and `not file {path}` — exactly what `try_files {path} /index.html` used to rewrite
  — to the API (`spa_document`), with `header_up -Cookie -Authorization`, and serve the local
  `index.html` with a `200` (`spa_shell`) when the answer lacks `X-Tcglense-Document`
  (`handle_response`: an API without `WEB_SHELL_URL`/`WEB_ROOT` or too old, the startup gate's
  `503`, a missing shell) or when the upstream is down (`handle_errors` on 502–504, gated by the
  `spa_document` var so only documents fall back). Keep the marker name, the marker-less `503`
  and both Caddyfiles in step; `docker-compose.prod.yml` sets `WEB_SHELL_URL:
  http://web/index.html` (a real file there, so the fetch is served from disk, never looped
  back to the API). Every other topology (combined image, `do.Caddyfile`, App Platform) sends
  everything to the API already.
- **URL-backed pagers are links.** `CardPagination` (`linked`, default `true`) renders Prev/Next
  as `<a href>` to the current URL with `?page=` set (page 1 drops the key; every other query
  key and the path kept; `rel="prev"`/`"next"`), a disabled end with **no** `href`
  (`aria-disabled`), a plain left click still going through the model; a pager over local
  state — a sealed product's per-section pages (`ProductCardsSection`) — **must** pass
  `:linked="false"`, or the link lies. `ReleaseWindowStepper`'s enabled steps are `?month=`
  anchors (the query `useReleaseCalendarNav().goTo` writes), a disabled end a disabled
  `<button>`. `lib/plainClick.ts` `isPlainLeftClick` is the one "take this click over" rule
  (also `MoverRow`, `useDetailModalLink`) — modified/middle clicks follow the `href`. The links
  exist for **discovery** (a crawler reaching what later pages list), not to get the paged
  URLs indexed: the listing's canonical still omits `?page=` / `?month=` (`seo.ts`'s
  `canonicalPath` rule — paginated variants collapse onto one canonical); never add the page
  to a canonical to "index" it.
- **Sitemap `<lastmod>` is honest or absent** (`handlers/sitemap.rs`). A card or sealed
  product carries the date its row last actually changed — `cards`/`products.updated_at`,
  bumped only by a real datum change (a price move included) and never wholesale
  (§ Price alerts) — through `change_lastmod` (a future stamp clamped to today; a pre-2000
  stamp, i.e. zeroed, falls back to the release date). **Known exception (open follow-up):**
  a nonfoil base card with a foil-★ sibling is re-stamped on every card re-import — Scryfall
  sends it with a `NULL` `price_usd_foil`, the guarded upsert sees that against the copied
  price as a change, and `enrich_foil_variant_prices` then writes the copy back — so those
  URLs' `<lastmod>` reads the latest sync even when nothing moved. A card set, sealed-catalog set,
  precon-set page or precon carries its **release date** (`release_lastmod`; no honest change
  stamp exists — `card_sets.updated_at` is a sync touch, `precon_decks` is rebuilt wholesale),
  omitted when future, unparseable or before 1990. The index's entries carry the latest
  sync. The chunk queries read `updated_at` off the primary-key range scan's heap fetch —
  **never index `updated_at` for this** (it would break `idx_cards_listing`'s `INCLUDE` rule
  and make every price write non-HOT; § Search and indexes).

Rationale: [`tradeoffs.md` § Server-rendered page documents and sitemaps](./tradeoffs.md#server-rendered-page-documents-and-sitemaps).

## Images, Secret Lair drops and catalog ingest

- Card images are cached lazily on first view — self-hosts **never bulk-download**;
  image fetches are host-allow-listed with redirects disabled. **Don't add any bulk
  image path** — the one sanctioned exception is the opt-in fingerprint build
  (`FINGERPRINT_BUILD_ENABLED`, default off); read `docs/tradeoffs.md` §Visual card
  scanner before touching it.
- **The scan index holds one row per distinct face image, and a scan never answers without
  visual support.** `fingerprints::face_small_urls` is the one place that decides which faces
  are hashed (own image only, URLs deduped, `art_series` backs excluded); pending work is per
  `(card, face)`, so widening what is hashed stays a backfill, never an `algo_version` bump
  (that is for a change to the hash itself). `ScanRequest`'s `set_code` + `collector_number`
  may only surface a printing already within `FINGERPRINT_MAX_DISTANCE` that `top_k` cut off —
  at its true distance, at most one, appended — and are validated before any lookup; the
  no-index 404 keeps `code: "scanner_unavailable"`.
- **Card image slots are semantic sizes; the format is whatever the provider URL says.**
  `cards.image_*` / `StoredFace.image_*` are filled from Scryfall's `image_uris` by the one
  `ImageUris::slot_*` mapping (new WebP/`jpeg` keys first, legacy JPEG keys as fallback) —
  never read a raw `image_uris` key elsewhere. The image cache derives extension,
  `Content-Type` and cache identity (disk path, bucket key, negative-cache key) from the
  resolved URL (`images::image_format`), **never from the requested `size`**. `size=png`
  falls back to `large` (one step, never recursive). Rationale: `docs/tradeoffs.md`
  §Images & assets.
- **The optional image bucket (`IMAGE_BUCKET_*`) is the same lazy cache, durable.** When
  configured it is the store (over disk and `CDN_MODE`; `base_dir` untouched), keyed exactly
  like the disk layout (`<game>/<size>/<key>.<ext>`, the negative-cache identity). An object
  is written **only** by the cache-or-fetch core after a live view missed (or found it
  stale — next bullet) and the provider answered 2xx with a non-empty body —
  **`ImageCache::fetch_bytes` (the fingerprint build)
  never reads or writes it**; writing there would be the forbidden bulk image path. The
  store **fails open**: any bucket outcome but `200`/`404` is a miss that falls through to
  the provider (still under the `fetch_limit` permit and `fetch_tracked`), a failed PUT
  still serves, and those warnings stay throttled. Config is all-or-nothing at boot
  (`config::resolve_image_bucket`), keys redacted in `Debug`, and a presigned bucket URL is
  never logged (only bucket + key). Seams: `catalog/images/bucket.rs`,
  `ImageCache::get_via_bucket`. Rationale: `docs/tradeoffs.md` §Images & assets.
- **A stored image is refreshed lazily when its image version moves.** The version is the
  stored URL's `?<epoch>` (Scryfall's `image_updated_at`, rewritten by every bulk sync), read
  by the one `images::image_version` seam (whole query, ASCII digits, fits `u64`, else
  `None`). The store records the version a copy was fetched for — bucket metadata
  `x-amz-meta-source-version` (signed; an unmarked legacy object is judged by
  `Last-Modified` against `version + LEGACY_MARGIN`, 2 days), disk the file's mtime (set on
  the temp file before the rename and read back — a coarse-mtime filesystem that rounds it
  below the version gets "now" instead; no margin) — and a copy is stale iff **strictly older**
  (`<`, never `!=`: instances sharing a bucket, or a DB restored from an older snapshot,
  must never re-fetch back and forth); the rule is `catalog/images/freshness.rs`. Refresh
  happens **only inside the cache-or-fetch core when a live view hits a stale copy** (same
  permit, `fetch_tracked`, overwrite in place) — never a sweep, scan or proactive pass:
  that would be the forbidden bulk path. **Every refresh attempt that reached the provider,
  success included, is remembered under its own key** (`freshness::refresh_key`,
  `<identity>?v=<version>`, recorded in `ImageCache::fetch_refresh`) for the negative-cache
  window → at most one provider request per asset version per window per process; later
  views serve whatever the store holds, so a failed refresh (transient, definitive or an
  empty body) or a failed store write **serves the stale copy** until the window passes
  rather than re-downloading per view. Never the asset's plain key — that would turn a
  servable image into a 6 h 404; a newer version is a new key, refreshed at once. A `None` version never refreshes: TCGplayer
  product URLs, and set icons (`get_svg` passes `None`). The object key / disk path is
  unchanged; `fetch_bytes` still never touches the store; `CDN_MODE` without a bucket has
  nothing to refresh.
- **Secret Lair drop titles are a runtime overlay, not just a static file.** They aren't in
  the bulk card API, so `scryfall::drops` is a swappable `RwLock<Arc<Tables>>` **seeded** by the
  committed `scryfall/sld_drops.json` (still the offline fallback; `gen-sld-drops.mjs` regenerates
  it) and **swapped** daily: the mirror origin (`MIRROR_ENABLED`) scrapes Scryfall's galleries
  (`scryfall::sld_scrape`) and serves it at `/api/mirror/scryfall/sld-drops`; every other instance
  imports it from the mirror (`scryfall::sld_sync`, `SLD_DROPS_IMPORT_ENABLED`, default on) — a
  self-host **never scrapes Scryfall itself**. **The galleries are a registry, not one page**
  (`drops::GALLERY_SETS` — set code + the **noun** its sections go by — mirrored by the script's
  `SETS`): Scryfall files The Zeta Set (`slz`, the Secret Lair release above) under three
  print-treatment sections — Photocopy / Photocopy Negatives / Color Banding — that its card
  data doesn't distinguish (every printing is black-bordered, full-art, nonfoil, no promo type),
  so the set page showed one "Full Art" group until its gallery joined the scrape; a future
  Secret Lair set filed the same way is one registry entry, one script entry, and a
  `gen-sld-drops.mjs <code>` run to seed it. **A section is called what the registry says**:
  `drop_noun` (`drop` / `treatment`) rides `Set`, `CollectionSet` and `Card`, and the SPA builds
  every group label from it (`useSetGrouping.dropNoun`, `CardMetaList`) — never the literal word
  "drop", which would present a print treatment as a product. `sld` is the **primary** set — its
  failure fails the run, and `install_snapshot` **rejects a snapshot missing the `mtg/sld`
  set** — so a broken scrape can't wipe the good table; a **secondary** set's failure keeps that
  set's last-good table (`sld_scrape::resolve_set`: the store's, else the committed seed's via
  `drops::seed_table`, so an upgraded instance whose persisted snapshot predates the set still
  carries it), never an omission, which would flap the content version — and the run is recorded
  as carried forward (`Scrape::carried_forward` → the `ingest_state` detail), not as clean. The
  sealed-contents derivation reads **only `sld`** and its version gate hashes **only that table**
  (`DropTable::content_version`, not the snapshot's `content_version`, which is the mirror
  `ETag`'s) — a Zeta change must never re-walk `AllPrintings`; the per-drop release heads-ups
  read only `sld` too (`release_alerts`): a Zeta section is a treatment, not a product or a
  separately-dated release. Each successful scrape/import is
  **persisted** to the DB (`scryfall::sld_persist`, the `sld_drop_snapshot` singleton table) and the
  store is **reseeded from that persisted snapshot at boot** (in `scryfall::sld_tasks`, before the
  `initial_delay` deferral) — so a restart serves the last-good drops, not the committed seed, and
  the deferral/`304` stay correct; the committed file is only the first-boot/offline fallback. Don't
  drop the reseed-before-defer ordering or persist on a `304`/`Unchanged`. `drops::table()` returns an
  owned `Arc<DropTable>`, and `sld::derivation_version` reads the **live** snapshot (computed, not
  memoised) so a refresh propagates to the sealed-contents gate — keep both dynamic.
- **Every field of a Scryfall bulk-catalog entry is optional, and the files are gzipped
  JSONL.** `cards`, `rulings`, `art_tags` and `oracle_tags` all start from the one
  `/bulk-data` document, so a *required* field there is a single point of failure for the whole catalog: when upstream
  swapped `download_uri`/`size` for `jsonl_download_uri`/`compressed_size` (2026-07), serde
  rejected the list and every import died as "network error contacting the card-data source"
  — silently, since existing rows just went stale. Read the location through
  `BulkData::file_url`/`transfer_size`, never the fields. The files are served
  `Content-Type: application/gzip` with **no `Content-Encoding`** (so reqwest's transparent
  gzip never applies) and the mirror passes those bytes through compressed: `client::json_lines`
  is the one seam that sniffs the gzip magic byte and inflates, and every bulk consumer must
  read through it rather than wrapping the stream itself. `cargo test -- --ignored
  live_bulk_catalog` is the manual canary when an import starts failing with a decode error.
  Those consumers share **one fetch per tick**: `catalog::refresh_all` builds a
  `client::BulkCatalog` and lends it to each, so a new dataset takes the borrow and reads
  its entry via `BulkCatalog::entry` rather than adding another identical request (they were
  three, and each was its own chance for a transport blip to cost *that* dataset a full
  `SYNC_INTERVAL_HOURS`; `oracle_tags` was the fourth and took the borrow). A failed catalog
  fetch skips them all and deliberately writes **no**
  `ingest_state` error: no import was attempted, so each dataset stays legitimately `complete`
  at its current version and the next tick's gate short-circuits instead of forcing a needless
  re-download — a `mark_error` there would defeat the gate, since every version gate tests
  `status == "complete"` *first*. Nothing in this path retries, and reqwest's own retry is
  compiled out (`is_retryable_error` has bodies only under the `http2`/`http3` features, which
  `Cargo.toml` doesn't enable), so a single lost packet is a lost sync interval.
- **Tagger tags are one engine over a `TagKind`; a new tag kind is a kind, never a forked
  module.** `scryfall/tags/` ingests art tags (keyed on `illustration_id`) and oracle tags
  (keyed on `oracle_id`) through the same parse → hierarchy expansion at ingest → version gate
  (the tag file's `updated_at` folded with the card dataset's imported version; an empty card
  catalog defers without stamping) → zero-row wipe guard → both tables swapped in one
  transaction; each kind has its own `ingest_state (mtg, <dataset>)` row and its own two tables
  of one shape. The dummy seed (`scryfall/dummy/tags.rs`, upsert-only, no `ingest_state` row),
  the search leaf (`compile/tags.rs` `tag_leaf::<K>` — only the kind's fixed table/column
  constants are interpolated, both values bind), the HTTP cores (`handlers/catalog/tags.rs`)
  and the MCP lookup (`mcp/tools/tag_lookup.rs`) are each written once over it, so a fix to one
  lands for both. Only the wire DTOs differ (`ArtTagEntry` / `OracleTagEntry`), because
  `count` is artworks for one and cards for the other. The deck analysis roles panel does
  **not** read oracle tags (`docs/tradeoffs.md` § Data ingest & datasets, "Tagger oracle tags").
- **The card-sync tick self-heals — keep all four legs** (the 2026-08 outage: a stranded
  `CARD_SYNC` advisory lock plus a boot-anchored 24h ticker cost a week of daily price
  snapshots). (1) The schedule anchors to the **start** of the last *completed* tick, persisted in
  `ingest_state` (`(all, sync_tick)` via `catalog::sync_state` — the status route pins to the
  card-data dataset, so bookkeeping rows there never surface) — never its finish, which moved
  every tick later by the last one's duration — or, with `SYNC_TIME_UTC`, to that time of day;
  `catalog::sync_schedule` is the one place that decides it. Ticks are therefore a fixed time
  apart, so a cadence gate *inside* the tick must allow for reaching it sooner than last time
  (`spellbook::ingest::upstream_due` takes the nearest tick), or it skips a whole tick. A skipped, errored, or
  timed-out attempt retries in minutes-to-an-hour, never a full `SYNC_INTERVAL_HOURS`. (2) The
  tick body is bounded by `SYNC_TICK_DEADLINE`, so a wedged await can't hold the leader lock
  forever. (3) `capture_snapshots` runs **before** `refresh_all` and `snapshot_all` after it,
  so a killed or hung import can't cost the day's history row. (4) A lock lease turns on
  server-side TCP keepalives (a holder that dies without closing its socket is reaped in
  ~2 min) and a lost `try_acquire` logs the holder from `pg_locks` — a `state=idle`, days-old
  holder is a zombie for `pg_terminate_backend`. `record_completed` **only when every provider
  pass succeeded** (`refresh_all`'s flag): stamping an errored or timed-out tick would freeze
  the catalog for a full interval with restarts as no-ops, since the boot deferral reads that
  stamp. The TCGCSV backfill is **gap-aware** (issue #655): every run re-plans from per-day
  `GROUP BY` row counts over both history tables (`tcgcsv::gaps`) and walks exactly the missing
  days — zero-count, or under a quarter of the median nonzero day; the threshold is lenient on
  purpose, since a healthy TCGCSV-filled day counts low (USD-only, TCGplayer-joinable entities
  only) and must not re-fetch forever. It's spawned every boot, a no-gap run is two count
  queries, and its `ingest_state` row is observability only (no completion gate, no resume
  cursor — a filled day stops being a gap). It still holds its own `PRICE_BACKFILL` lock for
  the walk's whole duration, or concurrent boots would double-walk the same gap days.
- **A wholesale swap of an index-only-scanned table is vacuumed by its writer.** The tag
  ingest (`scryfall::tags::store`, once for both kinds: mapping + tag table), the rulings
  ingest and `spellbook::ingest::replace_combos` delete and re-insert their whole table in one
  transaction; right after the commit — only on a pass that swapped, Postgres only, never
  inside the transaction, a failure a `warn` — they call `catalog::vacuum_analyze`. Autovacuum
  can't be relied on: its one pass tends to land mid-load, and an unchanged daily re-import
  never reaches its 20% trigger again (measured on a fresh real-catalog sync:
  `card_oracle_tags` 0 of 5,113 pages all-visible, `card_rulings` 0 of 3,097, so every
  "index-only" scan of the `otag:`/`art:` leaves, the tag browse and the stats walks paid a
  heap fetch per row). Two details keep the pass effective: the swap transaction commits
  with a local WAL flush (`catalog::commit_swap_synchronously` raises a transaction-local
  `synchronous_commit` from `off` to `local`, never touching a stricter setting and never
  waiting on a standby — under `off` a `VACUUM` can't mark pages of a commit whose WAL isn't
  flushed),
  and `vacuum_analyze` runs every `VACUUM` before any `ANALYZE`. A new swap-rebuilt table
  joins this list; pinned on live Postgres by `tag_swap_leaves_its_tables_all_visible_on_pg`.
- **A whole-mapping tag read is `scryfall::tags::walk_by_tag`** (written once over
  `TagKind`): one row per tag — the targets joined by `Dialect::string_agg_function`
  (`group_concat` / `string_agg`) plus their `COUNT` — keyset-paged by slug along the
  `(game, tag_slug, target)` index, a streaming aggregate on both backends (no sort, no
  join); a group that doesn't split into exactly its count (a target containing the
  separator) is re-read row by row. Consumers (almanac function tags + colour pie, artist art
  tags) fold each tag's targets order-free. Reading the mapping a row at a time costs the
  driver per row — 433k / 1.02M rows against 4.5k / 11.7k tags.
- **A pass that `UPDATE`s a table whose reads rely on index-only scans, after that table's
  post-rebuild/post-sync `VACUUM`, must re-`VACUUM` it** (Postgres only, through
  `catalog/mod.rs`'s `maintain_*` passes: logged, a failure a `warn`, never failing the tick).
  Index-only scans are only heap-free while the visibility map is fresh, an `UPDATE` clears it
  on every page it touches, and default autovacuum won't notice a churn under 20% of the
  table — so the map stays stale until the next rebuild. Measured (`docs/tradeoffs.md`
  §"Release calendar cold reads"): the exclusivity stamp re-writing 69k `sealed_contents` rows
  right after `maintain_sealed_tables` took the table from 20,734 all-visible pages to 2,453
  and left the calendar's lookup at 816 cold page reads instead of 23. Today's instances:
  `maintain_sealed_contents` after a stamp that changed rows
  (`tasks::refresh_sealed_exclusives`, both tick and boot), and `maintain_cards` at the end
  of `refresh_all`, **after the tick's last `cards` writer** (the Scryfall upsert, the
  foil-price enrichment, the foil fold) — a new pass that writes `cards` inside the tick goes
  before it, or moves it. The accepted exception is `precon_decks`: `refresh_precon_values`
  rewrites `price_cents` right after `maintain_sealed_tables` and nothing re-vacuums it — the
  table is ~48 pages and read through the heap, so there is no index-only scan to protect.
- `SEED_DUMMY_DATA` is upsert-only — point it at a fresh/dedicated DB.
- Dep pins: `jsonwebtoken` keeps `default-features = false` with exactly one crypto
  provider (`aws_lc_rs`, shared with rustls); enabling no provider panics and enabling
  both providers requires manual selection. `reqwest` deliberately has **no** overall
  timeout (streaming bulk downloads) — don't "fix" that when bumping.
