# AGENTS.md

Guidance for working in this repository. This file is the always-loaded core and is kept
deliberately short; the detail lives in `docs/` — read the relevant one **before** working
in its area:

- [`docs/invariants.md`](./docs/invariants.md) — the full text of every "don't break this" rule listed one-line-each below: the seams that enforce it and the couplings a change must keep in step
- [`docs/tradeoffs.md`](./docs/tradeoffs.md) — the *why* behind those rules and every deliberate trade-off; read it before "fixing" anything that looks odd
- [`docs/api-contracts.md`](./docs/api-contracts.md) — every HTTP endpoint, wire shape, the search syntax, caching/ETag/sitemaps, import mechanics
- [`docs/architecture.md`](./docs/architecture.md) — the annotated file map for `api/src/` and `web/src/`, plus test organization
- [`docs/design-system.md`](./docs/design-system.md) — design tokens (`web/src/assets/main.css`), the status/foil/rarity color vocabulary, chart-palette validation, and the artifacts coupled to any palette change
- [`docs/operations.md`](./docs/operations.md) — running, commands, CI, e2e, releases, Docker, and the full environment-variable reference (authoritative: `api/src/config.rs`, `api/.env.example`)
- Self-hosting / deploying: [`docs/self-hosting.md`](./docs/self-hosting.md) (deploy hub), then [`docs/deploy-digitalocean.md`](./docs/deploy-digitalocean.md) (Droplet, recommended) · [`docs/deploy-app-platform.md`](./docs/deploy-app-platform.md) (PaaS)

**TCGLense** tracks trading-card games: a card catalog (MTG first, via Scryfall),
singles + sealed-product price history (TCGCSV, MTGJSON), per-user collections and a
wish list (Archidekt/Moxfield/CSV import), decks with server-side analysis, preconstructed
decks, price alerts, play-aid tools (a life counter, pod/league tracking over it, and an online
manual table),
email-first auth (Turnstile + rate limiting), and a public API with scoped `tcgl_` API keys
(OpenAPI at `/api/openapi.json`, Scalar UI at the SPA's `/docs`) — or, opt-in, `tcgo_` OAuth
2.1 tokens for apps and remote MCP clients.

| Dir    | App                     | Stack |
|--------|-------------------------|-------|
| `api/` | Backend (HTTP JSON API) | Rust 2024 · axum 0.8 · SeaORM 1.1 · SQLite by default, Postgres picked at runtime by the `DATABASE_URL` scheme · JWT (HS256) · Argon2 |
| `web/` | Frontend (SPA)          | Vue 3.5 · Vite 8 · Pinia · TanStack Query (vue-query) · vue-router · Tailwind 4 · shadcn-vue · TypeScript |

The `tcglense` **CLI + TUI** client lives in its own repository —
[PNRxA/tcglense-cli](https://github.com/PNRxA/tcglense-cli) — and is **not** in this tree.

**Search trap:** `.claude/` is gitignored but holds nested full-repo worktrees. Scope
repo-wide greps/finds to `api/` and `web/`, and never edit a file through a
`.claude/worktrees/…` path — that silently changes a different branch's checkout.

**No private memories:** don't stash project knowledge in a per-user/agent memory store —
put it in the repo (this file or `docs/`) via a PR so every agent sees it. A new
load-bearing rule goes in `docs/invariants.md` **plus** a one-liner in the list below.

**Scoping a "review since `<tag>`":** pin the commit range and re-verify `HEAD` before you
finalize — `main` advances by squash-merge, so a `git diff v<x>..HEAD` scope can grow while
you work.

## Run & verify

```sh
cargo run        # api/ — :8080; migrations on boot; needs a real JWT_SECRET; first run: cp .env.example .env
npm run dev      # web/ — :5173, Vite proxies /api; first run: npm install (Node ^22.18 or ≥24.12)
```

`./scripts/dev.sh` runs both (and refuses already-taken ports — a stale server holds the
port). Default DB: `api/tcglense.db` (SQLite; WAL sidecars are normal). Everything else
(Postgres, command matrix, CI, releases): `docs/operations.md`.

**Before calling a change done:** `cargo check` + `cargo test` for `api/` work;
`npm run type-check && npm run lint && npm run test:unit -- --run` for `web/` work.
Also format: `cargo fmt --all` (in `api/`) and `npm run format` (in `web/`) — CI's `format`
job gates both. CI runs the test suites, a **ts-rs drift check** (generated types in
`web/src/lib/api/generated/` must match the Rust DTOs) and the `format` gate, but **not**
lint/clippy — the checklist above is the only thing catching those.

**e2e gotcha:** Playwright starts only the *web* server; run the API yourself with
`SEED_DUMMY_DATA=true`, or the specs **silently skip**. Gate on `/api/ready`, never
`/api/health` — details in [`docs/operations.md`](./docs/operations.md#running-the-e2e-tests-locally).

## Where code lives

Skeleton only — the full annotated map is [`docs/architecture.md`](./docs/architecture.md).

- `api/src/`: `router.rs` (every route + middleware) · `handlers/` (incl. `shared/` seams
  and `tools/`) · `entities/` + `migrator/` · `auth/` · `catalog/` (GAMES registry +
  per-game dispatch) · providers (`scryfall/`, `tcgcsv/`, `mtgjson/`, `spellbook/`) ·
  `collection_import/` · `deck_import/` · `oauth/` (authorization server) · `mcp/` (the
  remote MCP endpoint) · `security_tests/` (HTTP-level suites driving the real router).
- `web/src/`: `views/` + `router/` · `components/` · `composables/` (query hooks) ·
  `stores/` (Pinia) · `lib/api/` (typed client; `generated/` = ts-rs wire types).

## Adding a backend feature

1. **Entity:** `entities/<name>.rs` (`DeriveEntityModel`); export from `entities/mod.rs`
   **and** `entities/prelude.rs`.
2. **Migration:** the date prefix is **frozen** — files are `m20240101_0000NN_<name>.rs`;
   increment only the counter. Register in `migrator/mod.rs` in **two places**: a `mod`
   line + a `Box::new(...)` entry in `migrations()`.
3. **Handler + route:** module under `handlers/`, wired in `router.rs`. Return `AppError` —
   never `unwrap`/`expect`/`panic!` on a request path. SeaORM query API only (anything raw
   goes through `db::Dialect` or it breaks one backend). Use `JsonBody<T>`, not raw
   `Json<T>`. Pick the right cache group in `handlers/cache.rs`; consider a
   `security_tests/` suite. Any public/API-key JSON endpoint needs a `#[utoipa::path]`
   (+ `ToSchema` on its DTOs, a `__path_*` re-export from the group `mod.rs`) registered in
   `openapi.rs` — its `coverage_drift` test fails until every route is documented or in
   `INTENTIONALLY_UNDOCUMENTED` with a reason.
4. **Wire types:** derive `ts_rs::TS` on response DTOs (`#[cfg_attr(test, derive(ts_rs::TS))]`).

Adding a TCG = a `Game` in `catalog::GAMES` + a provider module + one arm each in
`catalog::refresh_all` and `catalog::seed_all`.

## Adding a frontend feature

- **Wire types are generated:** derive `ts_rs::TS` on the Rust DTO, run `cargo test` from
  `api/` (only `cargo test` regenerates). Never hand-edit `lib/api/generated/*.ts` —
  **except** `generated/index.ts`, a hand-maintained barrel (as is `lib/api/index.ts`).
- **Server state → vue-query** via `useAuthedQuery`/`useAuthedMutation` (public pages use
  plain `useQuery`; never `authFetch` directly for reads). Invalidate dependent queries
  after mutations; set a per-query `staleTime`. Reactive params go **inside** `queryKey`
  as refs/computed, never `.value`. **Client state → Pinia**; never duplicate a datum in
  both. Do **not** wrap `stores/auth.ts`'s refresh in vue-query.
- **Pages:** view under `views/` + route in `router/index.ts` **and** a row in the API's
  `handlers/spa/routes.rs` `ROUTES` (else the API 404s it); authed pages need
  `meta: { requiresAuth: true }`; per-view head tags via `usePageMeta()` — a public,
  indexable page puts its wording in `lib/pageMeta.ts` (+ a server `Page` kind and golden
  cases) so the API serves it in the HTML.
- **UI primitives:** `npx shadcn-vue@latest add <name>`; hand-written ones copy
  `components/ui/button/Button.vue`. Don't import `@vueuse/core` (transitive only); use
  `defineModel` for v-model.
- **Color is tokens, never palette classes:** `success`/`warning`/`info`/`destructive`,
  `foil`, `rarity-*` (chip idiom `bg-<token>/15 text-<token>`), never `emerald-*`/`amber-*`
  literals — `docs/design-system.md`.

## Keep it maintainable

- **Collection and wish list are twin surfaces — extend the shared engine, never
  copy-paste one to build the other.** Seams: `handlers/shared/holdings.rs`,
  `web/src/lib/api/holdings.ts` (`makeHoldingApi`), `composables/holdingQueries.ts`
  (`makeHoldingQueries`), `useHoldingsLanding`/`useHoldingsBrowse`. Asymmetries are
  flags/config in the seam, not a forked file.
- **Rule of three:** grep for an existing seam before hand-rolling a helper
  (`auth/secret.rs`, `catalog/ingest_state.rs`, `handlers/shared/`); a third copy means
  extract it.
- **One concern per file:** split orchestration / pure algorithm / bookkeeping (the
  `ratelimit/` and `mtgjson/ingest/` directory modules are the pattern). ~500 lines is the
  smell threshold — judge cohesion, not length.
- **Views stay thin:** engines in composables, repeated markup in presentational
  components; a `<script setup>` past ~150 lines is probably an unextracted engine.
- **Refactors are pure moves:** verified by the full suites and a zero-diff
  `web/src/lib/api/generated/` after `cargo test`.

## Don't break these

One line each. The full rule, its seams and its couplings are in
[`docs/invariants.md`](./docs/invariants.md) — **read the section before touching the
area**; rationale: `docs/tradeoffs.md`; wire shapes: `docs/api-contracts.md`.

**[Auth, email, API keys, rate limiting](./docs/invariants.md#auth-email-api-keys-and-rate-limiting)**
- Auth answers generically; password rules are validated before an email token is consumed; a missing/bad CAPTCHA token is **400**.
- No email provider = the local dev bypass; internet-facing configs refuse signups without a provider, a non-default `EMAIL_FROM` and Turnstile.
- API-key scope is the **extractor** (`AuthUser` reads, `WritableUser` writes → read-only key 403, `SessionUser` key management), never the HTTP method; bad key = 401; store only the hash; key creation takes the reset's per-user lock and re-checks the session generation; keep the per-user limiter `tcgl_`- and `tcgo_`-aware (session, keys and OAuth tokens share one bucket; it stashes a hit *or* a miss, consumed through the one `auth/bearer.rs` seam); those 403s carry a stable `code` (`read_only_credential` / `session_required`).
- Rate limiting **fails open**, CAPTCHA **fails closed**; `TRUST_PROXY_HEADERS` only behind a proxy that overwrites `X-Forwarded-For`.
- In-process work a REST route would do under `Analytics`/`Import` (an MCP tool) charges that class via `ratelimit::charge_user_class` — the middleware's own `charge`, one shared budget, never General — after the shape checks, before any DB work.

**[OAuth authorization server](./docs/invariants.md#oauth-authorization-server)**
- On iff `Config::oauth_enabled()` (`OAUTH_ENABLED` or `MCP_ENABLED`; MCP-only pieces stay behind `MCP_ENABLED`); off = no routes and a `tcgo_` bearer is a plain 401; only hashes stored; prefixes never `tcgl_`.
- A token is bound to the resource its grant approved (`OAuthAudience::Mcp` `/api/mcp` or `Api` `/api`) and is 401 at the other — every consumer names its audience (`resolve_access_token` / `PreresolvedOAuthToken::authenticate`); on REST it is `AuthMethod::OAuth(scope)` with API-key semantics (scope is the extractor, `SessionUser`/`MaybeUser` refuse it).
- The consent wording (`lib/oauthConsent.ts`) must cover every power the grant gets — for an API grant every `AuthUser`/`WritableUser` route (email, replace-import, deck deletion, username, publishing), for an MCP grant every tool (replace-import, publishing, public profiles, price alerts, life-game and league deletion, playing an assistant seat at the user's tables included) — so a new such route or tool means revisiting it.
- Consent + grant management are `SessionUser`; preview and approve share one validation; a bad client/redirect_uri is an HTTP error, **never** a redirect, and a later client error is data the page shows — no navigation without a click; client names lose control/bidi chars (and render in `<bdi>`); redirect URIs are https-or-loopback (loopback ignores the port).
- Codes are single-use (replay revokes the grant); refresh tokens rotate (reuse past a 5 s grace revokes the grant); RFC 7009 `/api/oauth/revoke` revokes the grant and always answers an empty 200; password reset revokes every grant, even one racing it (codes carry `session_version`; the exchange takes the reset's user lock); a grant lists the host its code went to; split deploys proxy `/.well-known/oauth-*` like `/sitemap.xml`.

**[MCP server](./docs/invariants.md#mcp-server)**
- `/api/mcp` exists only with `MCP_ENABLED`; auth runs **before** JSON-RPC and every rejection is a real 401 with `WWW-Authenticate: Bearer resource_metadata="…"`; it takes MCP-audience `tcgo_` tokens and `tcgl_` keys only (session JWTs and API-audience tokens are 401).
- Write scope is enforced in the one dispatch seam (`mcp/server.rs` `is_write_tool`, all fifty-five write tools of one hundred) → `isError`, nothing written; right after it the same seam refuses a write tool's undeclared argument (`preview` on a tool without one, a misspelled flag) or a non-boolean `preview` (`refuse_undeclared_arguments`, top-level keys read off the tools' schemas) → `isError`, nothing written, never the real write (a stray key inside a `play_action` move: `-32602`, `deny_unknown_fields`); the server instructions (generically) and every write-tool description (its closing sentence says what to show) require the user's explicit confirmation before a change — the only carve-outs are `change_life`/`undo_life_change`, callable on a change the user explicitly stated (never inferred; ask when ambiguous; `tools::life::STATED_CHANGE`), and the four play-table writes (`tools::play::PLAY_CARVE_OUT`: join/load/leave only on the user's explicit request naming the room, then moves at the assistant's own seat in that room without per-move confirmation — nothing else), both pinned by test.
- The server instructions stay ≤ 3,000 characters (`INSTRUCTIONS_MAX_CHARS` — clients truncate them), safety rules first, every other clause in the one tool description it concerns; every input schema goes through `tools::input_schema` (`strip_schema_noise`: no `$schema`, type-name `title`, `"default": null` or integer `format` — never a name, requiredness, type or bound); the tool list stays under `TOOL_LIST_BUDGET_BYTES` (trim first, raise it deliberately).
- A tool definition is prompt text: `///` doc comments on MCP input types and their enum variants are served to the model on every connection — implementer notes go in `//` comments; each fact is stated once (tool description or parameter, not both; never what the schema already says); the result is not narrated field by field; a parameter shared across tools (`game`, `preview`, …) keeps one core wording.
- `preview: true` (fourteen write tools; seam `mcp/tools/preview.rs`) is the real core on one transaction, rolled back — a savepoint per item, every read/write through it (never `state.db`), side effects and the assistant snapshot skipped, no id it drew in the answer, write scope and the real call's rate class kept; the collection imports are plan-only (`collection_import::Apply::Preview`, never `apply_plan`), a link import refuses it, `create_deck` has none; those tools' confirmation sentences say preview first.
- Tools call the in-process cores (search card leg — a bare name answers its newest non-★ printing via the importers' resolver; with a `filter`, the all-cards listing's own builder, no swap — `/prints`, the art- and oracle-tag lookups, the keyword glossary's `search`, the rulebook's `lookup`/`search` — a number-shaped query never falls back to words; one per-call byte budget, cuts named in `omitted` — the release calendar's `release_calendar` core, the deck snapshot cores (`take_`/`list_`/`restore_`/`delete_deck_snapshot`; `compare_decks`' snapshot side is `snapshot_deck_detail` + `diff_decks`), batch counts, `adjust_card_holding` / `adjust_product_holding` — deltas, never absolute sets — `move_card_holding`, and the catalog, holdings, analytics, import/export, precon, sealed-product, deck, sharing and price-alert handlers' own bodies split out as `pub(crate)` cores, plus the new `adjust_deck_cards` / `precons_shipped_in` / `holdings_export_page` / `delivery_status_for` / `missing_in_set_page` / `buildable_precons_body` (the cached ranking, decoded) / `buildable_precon_detail_for` / `buildable_precon_buy_list_for`, the life counter's `*_for` cores, one `adjust_life_for` per change, and the leagues' `*_for` cores — `add_league_match` is `create_match_for` or `attach_match_for`, `start_league_match` answers the life game) and keep their caps (exports are bounded pages); every tool doing an Analytics/Import route's work (deck + holdings analytics, buy list, shared cards, buildable precons — and `get_needed_cards` only with a `precon` — holdings export; add-to-collection, both imports, `create_deck`'s `from_opening`) charges that class in-tool (`tools/rate.rs`); stateless JSON only; `Host`/`Origin` validation stays on, derived from `PUBLIC_SITE_URL`; both limiters apply, per-IP (`IpRoute::Mcp`) **before** the per-user General bucket; no CORS beyond the Vite dev origin — browser-based clients are unsupported; an unmatched path keeps the router's own `no-store` 404 (the `unmatched` group merged last).
- Deck tools `load_deck` first (foreign/unknown = one "deck not found"), address sections by name (add/move create a missing one via `create_section_on` — a move only for an item whose source resolves — remove, update, delete, reorder and the printing swap never do; a deleted section's cards go to the core's fallback) and change cards as deltas through `decks::adjust_deck_cards` (one transaction, `touch_deck` first; a move and a printing swap are per item) — no call is atomic as a whole: sections and `create_deck`'s deck are written before the cards; `from_precon` is the precon copy core; `get_deck_analysis` keeps every caveat (null ≠ `[]`, the bracket a floor, a role odds group a floor, capped lists with exact counts); `get_product` and the product-holding tools keep the sealed wording rule (`distinct_cards`, only `contains` guaranteed; a holding counts sealed copies, never cards).
- Prompts and resources add no power: capabilities bare (no `listChanged`/`subscribe`); the six prompts (`mcp/prompts/`) are static text that keeps the confirmation rule, never widens the life carve-out and names only real tools (pinned by test), arguments sanitised, capped, quoted data; resources are the caller's own decks only (`tcglense://deck/{deck_id}`, the one template), read through `get_deck`'s core in its shape, list capped at `MAX_DECKS_LISTED`, foreign/unknown/any other URI = one "resource not found" (a deck in play against the caller's assistant: the deck seal's refusal instead).
- The play tools (`mcp/tools/play/`) seat the assistant in a seat of its own, resolved room code → the caller's assistant seat, re-checking every call that the caller still hosts or sits at the room (unknown/not-yours/no-longer-at-the-table = one not-found, no seat token to the model); every read is `view::snapshot_for` with **that** seat as viewer (never the user's), a peek answers only the call, every move is `registry::apply_for_caller` (the sockets' choke point; a refused move changes nothing, presence only marked by a read or an accepted move); a batch (`actions`, ≤ 20, a peek only last) is that choke point once per move in order under one table lock, stopping at the first refusal with earlier moves kept — `isError` only when nothing was applied; each seat's moves are charged to the socket's own bucket (`handlers/tools/play/bucket.rs`, all or nothing per call); the table hides hands, sideboards (a count) and library order, and the **deck seal** (`mcp/seal.rs`, one `DeckSeal` resolved per call in `server.rs`; rule in `handlers/tools/play/seal.rs`) hides every deck loaded at another seat of a room where the caller's assistant sits — lobby or playing, not finished, not closed, active within 12 h, its seat not out of the game (live table); its own seat's deck never; an MCP `leave_play_room` leaves a tombstone (`play_assistant_tombstones`) that keeps sealing while the room is a lobby, a human kick none: the dispatch refuses any call whose arguments name one under a `DECK_ARGUMENTS` key (any depth; a schema walk pins every deck-ish input key to that list) and the deck resource read, the listings go header-only (`DeckSummary::listed_for`), `find_decks_with_card` leaves the caller's out, and the cross-deck folds (`get_needed_cards`/`get_buy_list` from decks, `get_shared_cards` over all/a folder) refuse (`check_fold`) — an `isError` naming the table, never "not found"; MCP only (REST untouched); a precon/pasted list is not sealable (`join_play_room`/`get_play_table` ask instead); answers are hard-capped (rules text once per distinct card face per table or move summary — a peek carries its own — never a basic land's; 48 KiB table + peek, then counted cuts in `omitted`; `detail: "summary"` — the assistant seat's snapshot, and after a move its own patch (a batch's folded net), never `RoomState` — has its own smaller caps); `play_action`'s input mirrors `Action` exhaustively (host verbs + `set_position` never offered); the wait is bounded (≤ 45 s) on the room notifier — `change` (a new version) or `your_turn` (its turn, game over, its seat out, another seat's chat, a lobby change, a table the caller named no version/log id of), judged under the table lock on public state only — no DB connection held, one per seat (a newer wait ends the older), and ends at once when the room closes or leaves memory; `settle_seconds` (≤ 15) only extends it inside that bound, until the table is quiet — never for a wait begun in the lobby or a `your_turn` on an unseen table.
- A `handle` (one validation helper, one cap from the username limit) reads only what is public, through `handlers::sharing`'s resolvers — private ≡ unknown, one not-found per surface, "deck not found" for decks; the alert tools are rules only (channels as booleans, never a credential); `get_buy_list`'s Mass Entry link mirrors `web/src/lib/bulkBuy.ts`.

**[Collection & wish list](./docs/invariants.md#collection-and-wish-list)**
- Independent tables sharing the DTOs in `handlers/shared/holdings.rs`; external card ids; both counts zero deletes the row.
- A filter on *what is held* is a `ListParams` field resolved in `resolve_holdings_list`, **never a `q:` leaf** — the search compiler is shared with the CDN-cached catalog.
- The breakdown (`handlers/shared/breakdown.rs`) rides `analytics_cache` per surface — every wish-list card write must `bump_surface_holdings(Wishlist, …)`.
- The additive `…/cards/{id}/adjust` is the PUT's twin in one core (`shared/holdings_adjust.rs`): saturates at zero, write-first transaction (never read-then-write), same side effects as the PUT. The printing move (`shared/holdings_move.rs`) is that engine twice (`apply_delta_in`) in one transaction, both rows locked by writes first, lower card id first (so opposite moves can't deadlock); it refuses rather than saturates. Every multi-row `collection_items` writer (move, binder placement, import `apply_plan`) locks in ascending card id.
- Sealed-product holdings and public sharing ride the lower shared seams (`shared/product_holdings.rs`, `ProductHoldingSection`), gated by the same visibility flag; the product delta core (`shared/product_holdings_adjust.rs`) runs the card adjust's engine, and every product write's side effects go through `after_product_write` (Collection bumps analytics; a wish-list product write bumps nothing).
- A collection analytics read (`value-history`, `value-change`, `movers`, `breakdown`) rides `analytics_cache` under the Collection surface, joins `UserRoute::from_path`'s analytics rate class, starts from `collection/analytics_inputs.rs`, and gets its query key invalidated in **both** `holdingQueries.ts` and `productHoldingQueries.ts`.
- "What can I build" (`collection/buildable/`, `…/buildable/precons{,/{slug}{,/buy-list}}`) is a collection analytics read (Analytics class, from `decks::collection_supply`; only the ranking rides `analytics_cache` — the detail + buy list are per request — with the precon catalog version `MAX(precon_decks.id)` in the key, over a catalog-side memo keyed on that version + the price epoch and aged out at the body TTL): the deck proper (command zone + main, never the sideboard) folded by identity against the **whole** collection, copies owned capped per card, `share` over non-basic cards (`decks::is_basic_land_type_line`), missing cost at the cheapest printing with unpriced counted, never $0; the missing list **is** the needed fold with the precon as the demand (`precon_shortfall_rows`), its `summary` pinned equal to the ranking row.
- What a set lacks is one definition, collection only (`collection/missing.rs`): its printings are `catalog_cards` grid rows, a held ★ covers its base, each is valued at the cheapest non-etched finish (unpriced = counted, never $0), and the count is the enumeration, never `card_count − owned`.

**[Sealed products & booster odds](./docs/invariants.md#sealed-products-and-booster-odds)**
- **No number on a sealed product's page is a count of a copy's physical cards** (a per-pack expectation and one seeded simulation are the only exceptions, both qualified). `lib/productCounts.ts` is the one wording seam and mirrors `CardSection::classify`; sections split by source at ingest; exclusivity is a stored column stamped per sync tick, never re-derived in a read; a token is contents only if its printing is a Secret Lair (`sld`) token (own uuid-only bridge).
- Booster tables are rebuilt wholesale (ids never reach the wire; a flatten/variant/weight change needs a `DERIVATION_VERSION` bump); `total_weight` keeps unresolved cards; `fixed` sheets keep stored order; bounds (36 packs / 1200 cards) answer 422 before drawing; seedless `/open` is `no-store`; `/ev` answers `{ data: null }`, never 404; the shared RNG stream is a wire contract.

**[Decks](./docs/invariants.md#decks)**
- A container surface, not a holdings twin; `deck_card` has no `user_id`, so every route `load_deck`s first — foreign = **404**. Maybeboard is a column every "what is this deck" reader skips.
- A deck's colours are its command zone's when `rules::format_leads_with_command_zone`, else the union over the deck proper; every `DeckResponse` builds through `deck_headers`.
- Analysis is server-side (`handlers/decks/analysis/`): each read a `GET` on `AuthUser`, mirrored under `/api/u/{handle}` through the same `analyse_*` core (suggestions excepted — it reads the caller's collection). Deck writes invalidate the analysis query family client-side.
- The analysis stack sits behind one collapsible (`DeckOverview.vue`) whose chips are pure functions of the panel responses (`lib/deckOverview.ts`).
- Mana base cites Karsten's table; tokens and combos are provider data (NULL ≠ `[]`, `available: false` ≠ "no combos"); roles + bracket signals share one clause grammar (`analysis/signals/`) that declines when unsure; the bracket is a floor, only ever 2–5 (never 1), fast mana unmodelled, `BRACKET_RULES_AS_OF`/`_SOURCE` (the Wizards announcement) bumped with the encoded rules on every upstream revision, never for a rewording of our own copy; legality = `legality` (per card) + `rules` (per deck), names via `rules::answers_to`, the copy limit and restricted count folded by `identity_key` (a reversible `X // X` counts with its card; `fold_by_name` stays name-keyed); Rulebreaker effects read off the command zone only.
- The goldfish is stateless and bounded (SplitMix64 + Fisher–Yates, seedless mirror `no-store`, oversized library 422) — nothing on these paths goes per-copy.
- Group odds (`analysis/odds/`) are exact — a DP over membership classes, counts capped at each threshold, pinned against brute force — and bounded (4 conditions, 20 names, counts ≤ 8, `cards_seen` 1–30 → 422 first); a role group is a floor (`is_floor` + caveat, no `max`).
- Pricing's `total_usd` **is** `summary.total_value_usd`; cheapest is judged at the row's finish split; "swap all" is the per-card `PUT` batched client-side.
- Every clone goes through `decks::copy::insert_deck_with_cards` (a sealed pool too: the seeded `/open` replayed, seed required, into a `Pool` maybeboard — not owned, worded not guarded); the diff folds by card name; adding a deck/precon to the collection is `collection_import::merge_holdings` (additive, not idempotent, `Import` rate class).
- Snapshots (`decks/snapshots/`) are private: `load_deck` then `load_snapshot` (another deck's = 404), never under `/api/u/{handle}` or copied; restore is one transaction, `touch_deck` first, an auto snapshot (its undo) then sections + cards only (never the header) through `copy::insert_sections_with_cards`, skipping and reporting what no longer resolves; 25 manual (26th = 422) / 5 `auto` / 5 `assistant` (each pruned oldest-first among its own kind, never refused); an `assistant` snapshot is taken only by the MCP seam `before_deck_edit` (`mcp/tools/deck_snapshots/autosnapshot.rs` — the eight tools that edit an existing deck's sections/cards, real calls only, returned as `auto_snapshot`), in its own transaction before the edit, skipped while the deck's newest is under `ASSISTANT_SNAPSHOT_QUIET` (DB-only, under the deck-row lock) or when the capture fails `validate` — never blocking the edit, and never for a call refused from what the tool has read (a name clash, the only section, the section cap — decided before it; the last two with the core's own error); `decode` accepts every live deck state (names compared as stored) and a capture failing its `validate` is a 422 at take, never stored.
- Import/export is the sibling `deck_import/` pipeline (2000-row cap), never the `collection_items` reconcile engine.
- The needed list's `demand=sum|max` is a parameter on the one `needed_rows` fold (`fold::shortfall`; `max` scoped = the deck alone, never `sum`'s share; per-copy prices unchanged); `…/shared-cards` (Analytics class) reuses `needed/scan.rs` — held ≥ 1, two or more decks, identity over any printing and finish, maybeboards out, scope proved first (foreign deck/folder 404, both filters 422).

**[Binders](./docs/invariants.md#binders)**
- A container like decks (`load_binder`/`begin_binder_write` first, foreign = 404; one row = one copy in one slot, page derived client-side; every slot write locks the binder row first); `linked` is fixed at creation — a linked placement the collection can't cover is 422 `not_in_collection` unless `add_to_collection`, which adds only the uncovered new copies through `holdings_adjust::apply_delta_in` on the same transaction (seam `binders/allocation.rs`, collection rows locked first); over-allocation is flagged (`missing_from_collection`, newest placements covered first so a placement never flags its own slot), never repaired; a standalone binder never touches the collection; the public read (`BinderViewer::Public`) carries no collection-derived field (reservations included) — a signed-in visitor's "you own" overlay is their own collection, a separate authed `/owned` read by exact printing over filled slots only (`useBinderOwnership`), never on the payload; a set/product import (`binders/import/`: a set's printings via `set_grid_query`, a product's `guaranteed_cards`) is one `begin_binder_write` transaction through `place_in`, refused exactly as its dry run's plan reports (nothing, `!fits` — never truncated — or `not_in_collection`), standalone = `fill: all` only, `Import` class (create-with-import charges it in-handler, one transaction); its gaps are `binder_reservations` rows, never copies — a slot is filled xor reserved xor empty, any card landing on one ends it, a position-less placement takes its grid row's reserved slot first and skips every other; the SPA adds to the collection only after the user's explicit yes to a `not_in_collection` refusal (`useBinderPlacement`), and the cover colour is the one inline-style colour (`lib/binderColor.ts`).

**[Preconstructed decks](./docs/invariants.md#preconstructed-decks)**
- Catalog side, derived from MTGJSON's `decks[]` in the sealed sync and rebuilt wholesale: `slug` is the identity (a derivation change bumps `DERIVATION_VERSION`); `precon_overlay` fills upstream's dangling references and retires itself.
- Facets fold at ingest; the tile price is re-folded from live prices each tick (`precon_values`); every route shape reads one `filtered_query` (the collection's "what can I build" ranking too, via `filtered_precons`); the public payload never carries a per-user field — owned counts are separate authed reads.
- A row is a single finish — everything that makes deck rows folds by card; board → section is decided once in the copy (`Commander`/`Sideboard`); Secret Lair drops are dropped at derivation (`NOT_A_DECK_TYPES`).

**[Preconstructed-deck stats](./docs/invariants.md#preconstructed-deck-stats)**
- `/stats/precons` reads the browse's own population (`filtered_precons`, unfiltered); deck proper only, folded by card (`identity_key`, distinct decks), basics out (`is_basic_land_printing`); unknown ≠ 0 (explicit buckets, `null` amounts); one body per game per price epoch + `precon_catalog_version`, same for every visitor; the page is the stats hub's `precons` entry (`STATS_PAGES` in `lib/statsPages.ts` + the sitemap's) — one of the two stats pages with a server head (`Page::PreconStats`; the Commander landscape is the other, `Page::CommanderStats`).

**[Price alerts & release heads-ups](./docs/invariants.md#price-alerts-and-release-heads-ups)**
- REST is session-only, out of OpenAPI; the alert **rules** are also MCP tools (the REST cores, `load_alert` first), the delivery **channels** never (booleans + app URL only); edge-triggered against the live price column; Discord webhooks host-allow-listed and sent over `notify_http` (no redirects); credentials redacted in `Debug`; email off by default.
- The evaluator keyset-paginates and narrows by `updated_at` — **any new writer of `cards`/`products.price_usd*` must bump `updated_at`**, and nothing may stamp it wholesale (it is also the sitemap's card/product `<lastmod>`).
- Release heads-ups are two opt-ins on the same `alert_channels` row, latched in `release_notifications` on delivery; what counts as a release is decided once in `catalog::releases`, shared with the public calendar (a drop's "usual" sale schedule — a Monday or a curated confirmed sale day, else `sale_time_unknown` on its first date — lives beside it, calendar-only).

**[Thermal printers](./docs/invariants.md#thermal-printers)**
- On iff `PRINTERS_ENABLED` (off = no `/api/printers…` route; all out of OpenAPI); the `tcgp_` token (SHA-256 at rest) is accepted **only** by `PrinterDevice` on the device routes — which 401 every other credential — and is a plain 401 everywhere else (`resolve_principal` refuses the label first; MCP, the per-user limiter never resolve it); every user route is `SessionUser` (so `oauthConsent.ts` is untouched); foreign printer/job = 404.
- Pairing is a device code flow: preview and approve share `pairing::find_live` (one generic 404), approve takes the reset's user lock + re-checks the generation, caps 5 printers (422) and claims the code once; the token is minted in exactly one `/device/token` response (pairing spent + `token_hash` stamped in one transaction); password reset and unpair delete printers, jobs and approved pairings.
- Jobs are claimed at most once by a conditional `UPDATE` that also enforces the 10-min TTL (never delivered late, prune or not); rasters are validated (384 wide, ≤ 1600 rows, exactly 48 × height bytes) never interpreted, readable only by their printer while `sent`, dropped on every terminal state; the long poll (≤ 25 s) holds no DB connection — a per-printer `Notify` armed before each claim plus a 5 s re-check; own per-IP classes (pair 10, token 120, device 300, claim 30 /min).

**[Tools: the life counter](./docs/invariants.md#tools-the-life-counter)**
- Seats/events hang off `session_id` (`load_session` first, foreign = 404); a finished session is immutable (409) — bar a league attach's `league_player_id` (see leagues); `life` is written in exactly two places (tap + replay fold); `deck_id` xor `commander_card_id` (both = 422); links are FK-less and orphan-tolerant; extra counters ride `life_events.counter`, never new columns; layout + counter vocabularies are mirrored in `lib/lifeLayout.ts` / `lib/lifeCounters.ts`; the MCP life tools ride the same `*_for` cores (a seat's deck is a `deck_id` from `list_decks`; no layout/rotation input).
- Play stats (`life/play_stats/`, Analytics class): two scopes — every tracked game, and "your decks' seats" = the deck record's seat set (sums to it, pinned); events summed in grouped SQL; a knockout's source only from commander damage. The event aggregate (`play_stats/chains.rs`) is an index-only read of `idx_life_events_session_counter_chain`, its `GROUP BY` per dialect and merged per chain in Rust — an event's `session_id` is always its seat's session.

**[Tools: leagues](./docs/invariants.md#tools-leagues)**
- `load_league` first (a write: `begin_league_write`; foreign/other-league league, member or match = 404 on every route); standings and deck records are a fold over the league's matches → their **finished** linked life games → seats whose `league_player_id` is on the roster, never stored (`win_rate` null ≠ 0; a bye scores a win, never a game played; a deleted deck = unknown); a match's state (bye/pending/active/finished) is derived, a deleted game = pending; `league_player_id` is written only by the leagues module (start, attach — attach's metadata-only write to a finished game's seats is the one carve-out), never by a seat route or a rematch; a league never deletes a life session (deleting a match/league clears its links); pairing is server-drawn (`PlayRng`), start links its new game in one transaction; every league write locks the league row first (`begin_league_write`), then reads its gates through that transaction; a finished league refuses roster/round/match writes (409); the MCP league tools (`mcp/tools/leagues/`) ride the same `*_for` cores — General class, no preview, no carve-out, a default deck a `deck_id` the seal reads.

**[Tools: the online table](./docs/invariants.md#tools-the-online-table-play)**
- The engine (`api/src/play/`) is pure and the only writer of `RoomState`: every success bumps `version` by exactly one, appends at most one log line (none for a drag, or a `toggle_face` the table can't read — a private read), and reports a `Changes` whose `log_from` is post-trim.
- Hidden information is filtered in `view.rs` alone, per connection, through **one** predicate `view::sees_def` (library = count except its shown top — `view::shown_top`, derived, the same for every viewer, cleared with the peek, normalised and diffed into `Changes` by every `apply` — other hands = count plus cards `revealed` to all or `shown_to` that seat — owner-granted per card via `show_hand`, never a later draw, cleared with `revealed` on leaving the hand or on the owner's concede via `table::conceal`; a private show's unseen ids reach only its target's patch, a private `toggle_face` only the card's readers (`Changes::readers_only`) — face-down = an id with no `def`, spectators get the public view) — and the log says "a card" (only a public reveal names a hand card); `CardId`s are random per room, never catalog ids, and re-minted through one mechanism (`engine::Remint` in `Changes::reminted`, never `removed`; the old id only to the viewers who held it — `HeldBy`, widened by `private_to` for a privately shown hand card going face down — the new one never in `removed`) by every randomisation (`engine::library::remint`: shuffle, mulligan, `bottom_random`'s cards) and in both face-down directions (`moves::relocate`: face down out of a hidden zone — a library outside its shown top, an unrevealed hand, a sideboard — and face down back into one) so no known id survives one; a position-less battlefield arrival is placed in the engine (`engine::layout`, rows by visible type) and a face-down one always takes the creature row, so its position can't leak its type; leaving the battlefield resets `x`/`y` to 0.5, and every zone change into any zone but the battlefield (a draw, a mulligan included) lands the card on face 0.
- A card the actor's view lacks (`view::knows_of`: unshown library, another seat's unrevealed hand or sideboard) is `no_such_card` — code and message of a made-up id — at **every** card-addressing door, before any zone/ownership answer (`controlled`/`known_card`/`tracked_card`), so a remembered id never says which hand card went face down; a library id is addressable only if peeked or shown (else `NoSuchCard`); `move_from_library` is the no-look door (no peek made; graveyard/exile/battlefield/hand only — never the sideboard, an exhaustive match; face down onto the battlefield or into exile, where nobody may look — `visible_to: None`); a placement is `top`/`bottom`/`{ from_top }` (validated by both move doors; the sideboard is unordered and ignores it) and a library move logs where it landed.
- Control on the battlefield, owner everywhere else (a non-battlefield move lands in the **owner's** zone); `take_control`/`give_control` share one body (`cards::change_controller`; give = a battlefield card you control, to a live seat); `clone_card` copies only what `view::sees_def` (the one readability rule) lets the actor see — a face-down exiled card only its `visible_to` seat, as a named public copy — (else `no_such_card`, like a made-up id — `sees_def` takes the shown library tops, so it agrees with the view), and only from the four public zones — never from a hand (revealed or shown to the actor included), library (a shown top is readable but `wrong_zone`) or sideboard; own life/counters only (a no-op delta is refused); `Start`/`SetActive`/`EndGame` are the host's (the last two even once the host is out; an active seat's concede passes the turn, so an out seat never holds it); a token off the battlefield is deleted, and a seat owns ≤ 400 live tokens (copies included, `MAX_SEAT_TOKENS`); Magic's rules are **not** enforced.
- A **face-down card in exile** (only exile and the battlefield have face-down state; decided once, `moves::going_face_down`) is seen whole by its one `visible_to` seat alone (`sees_def`) — owner included, everyone else gets the scrubbed id (`view::scrubbed_exile_view`, `shown_to` empty), the log says "a card" moving into exile face down and "a face-down card" once there (turning a face-up exiled card down, or any card up, names it) — and answers to its owner **and** that seat (move, turn up, `let_look`; the one widening of `table::controlled`; a `face` on a card the actor can't read is ignored, never refused); turning it up or any move out of exile ends it; `visible_to` (exile) and `shown_to` (hand) never coexist — `relocate` clears both on every move; it carries no counters (turned down = cleared) and `counter`/`commander_cast` refuse it in `tracked_card` before reading the card — `wrong_zone` to owner/looker, `not_your_card` to others; the scrub zeroes `commander_casts`; `let_look` to an out seat or a no-op is `invalid`.
- Counters live on public-zone cards only (a companion in the command zone included; never a hand, library or sideboard — one check, `table::tracked_card` over `view::knows_of`: a card the actor's view lacks (another seat's sideboard or unrevealed hand card not shown to it, an unshown library card) is `no_such_card` to `counter`/`commander_cast`, a readable one in a hidden zone — a shown library top or a hand card revealed or shown to the actor included — `wrong_zone`) and **every** zone change clears them (`moves::relocate`, so every no-look library move too), into and out of the sideboard included (`commander_casts` is a per-card field that survives — a re-mint too); player counters are bounded free text (≤ 12 per seat, `PLAYER_COUNTERS` only suggestions), and a card ≤ 12 counter names (a new name held to the same bounds; an existing one always moves; a batch refuses whole on it); the monarch/initiative are taken by any seat still in and given up only by the holder, a concede leaves them unclaimed (same log line as its hand concealing and turn pass, never auto-passed), day/night by anyone in, seat flags own-seat only — all recorded, none automated; a no-op delta or set is refused, each arm with its own "already …" `invalid` message (no shared string) — `reveal_hand` on a fully revealed non-empty hand included, and `random_from_hand`'s `reveal` there too (an empty hand's reveal always succeeds).
- The **sideboard** is a hidden zone (owner sees ids, everyone else `sideboard_count`; another seat's sideboard id = `no_such_card` to every action; in only an owned non-token card; nothing but a move applies to your own — `clone_card` included, `wrong_zone` — and `sees_def` is the owner's alone there); a companion starts in the command zone in every format, not as a commander; the 400-card cap counts everything a seat brings.
- Batches (`move_cards`/`tap_cards`/`counter_cards`, ≤ 400 distinct ids) are **one** engine action (not the MCP `actions` batch of several): every id is checked by the single action's own check against the pre-state, then run through its own body (`moves::relocate` is the one log-free move body) — all or nothing, one version, one log line naming cards only when all may be named and ≤ 6, else a count; a batch of one logs as its single twin.
- Every random outcome (dice, coin, `random_from_hand`/`random_card`/`random_player`) is drawn by the engine from `PlayRng` — never client-supplied or seeded — and logged as one `random`-kind line for the whole table; `random_from_hand` is the hand owner's alone, uniform over the whole hand whatever is revealed or shown (the line names picks, never a position), its outcomes exactly discard/exile/reveal (never the sideboard), moved face up through `moves::relocate` (no re-mint, like any face-up hand → graveyard/exile move; its `conceal` ends a reveal or show) or revealed through the one `table::set_revealed` (the same flag as `reveal`/`reveal_hand`, `shown_to` untouched; an all-revealed hand = `reveal_hand`'s refused no-op), and names only cards that land public / get revealed (through the log seam); `random_card` only announces, never moves: graveyard/exile only, its candidates what `view::sees_def` lets a spectator read (the log's `hidden_label` asks the same predicate) — never a face-down exiled card, not even for its owner or looker (named in `cards` = `invalid`, like any unreadable pile card), and "K of the M" counts readable cards only — an id the actor can't know is there (library, another seat's hand or sideboard) = `no_such_card`, like a made-up id.
- A seat token (hashed at rest, `X-Play-Seat`) authorizes a seat — one 401 for every wrong case, guests via `MaybeUser` (API key = 403), host routes `SessionUser`, foreign/unknown room = 404; the one exception is an **assistant seat** (`play_seats.assistant_user_id`, `user_id` NULL, token discarded): owned by the account that hosts/sits at the room, one per account per room, never disturbing that account's own seat, and removed with that account's own seat (`seats::remove_seat_for`); rooms live in the registry (2s dirty sweep, 10-min eviction of an *idle* room — no socket, no assistant read/move/wait — only after a successful write, re-checked under the map lock with the table lock tried; an assistant's handle is re-validated under the table lock, `registry::adopt`, so no move lands on an orphan) and the lobby is `RoomSummary` through one `summary_from`.
- The socket bypasses both HTTP limiters (its own per-connection bucket, 20/s burst 40 — the same meter per assistant seat); close codes are `4001`/`4003`/`4004`/`4008`, and a patch that isn't `version + 1` means `resync`.

**[External ids, shopping lists & exports](./docs/invariants.md#external-ids-shopping-lists-and-exports)**
- Provider ids ride `CardDetailResponse` only; a buy list is rows with `tcgplayer_id` (stores in `lib/bulkBuy.ts`); the deck buy list reuses the `needed_rows` fold.
- Every export goes through `handlers/shared/download.rs`; the card `.txt` export builds from the listing's own query builders, is uncapped and streamed in chunks, and **never holds a DB connection while awaiting the client**; a view served by a different endpoint hides the button.

**[Cards: foil folds, etched, the shared DTO](./docs/invariants.md#cards-foil-folds-etched-prices-and-the-shared-card-dto)**
- A foil-★ star folds onto its base only under `foil_variants::same_printed_card`, decided once per tick into `cards.folded_onto_id`; every grid builds from `catalog_cards`; by-id lookups are exempt; set counts subtract folds via `FoldedSetCounts`; a non-provider `cards` column is denied in **both** halves of `flush_cards`.
- `cards.oracle_id` falls back to the first face's (`map_card`) — a `reversible_card` printing is a full member of its card's oracle group; name-keyed folds still see its `X // X` name.
- Etched is a price, not a holding (held and valued as foil); USD only.
- Per-printing detail goes on `CardDetailResponse`, never the shared `Card`.

**[Collection import](./docs/invariants.md#collection-import)**
- Replace-mode matching zero cards is refused; every import is one-off; Moxfield URL import is disabled by design (a 422 there is not a regression).
- Mythic Tools and ManaBox are file/paste-only; sniff order is Mythic → ManaBox → Archidekt → Moxfield → text list (text **last**); the line grammar is `text_list`, shared with deck import; a nameless line resolves to the newest non-★ printing, a named printing never falls back.

**[Search & indexes](./docs/invariants.md#search-and-indexes)**
- The universal search composes each surface's own seam under the every-word substring rule, never the Scryfall grammar; the card leg widens by set/number behind three guards (a code word confines only a number beside it to its set — its own arm keeps name-substring sets); SQL stays bounded and indexed (`indexed_name_like`, bound `set_code IN`); the response is the same for every visitor.
- A leaf that joins another table needs an index on **both** sides; an expression leaf and its index come from one seam (changing it needs a drop-and-recreate migration; a Postgres `/regex/` on a trgm column renders `indexed_text_expr` too); a surface that never shows the count reads `/cards/preview`.
- No leaf or fold plans as a per-row subplan (a correlated scalar subquery/aggregate; a correlated `EXISTS` Postgres turns into a semi-join, like `art:`/`otag:`, is fine): `prints`/`sets` are a grouped `oracle_id IN` on `m..090`'s index (the orphan/NULL-oracle fixed counts as `CASE` branches, only when one matches — never `OR` arms), the foil-★ arm a `cards.id IN`, Postgres `unique:` a hashed `MIN(id) … OR key IS NULL`, the card leg's ranking pushed into its fold — equivalence pinned in `catalog/rewrite_equivalence_tests.rs`.
- Card listings page through `shared/card_page.rs` (count without ORDER BY, ids then rows by id, never `.paginate()`); `idx_cards_listing`'s `INCLUDE` holds filter/sort columns the daily sync doesn't rewrite wholesale (`edhrec_rank` the deliberate exception), never a price or `updated_at`.

**[Market trends](./docs/invariants.md#market-trends)**
- `/api/games/{game}/trends` compares two whole-day slices of each price-history table (`m…050` seeks, keyset-paged, merged in Rust in integer cents) — never per-row subplans or full-history aggregates; the latest date is the completed-capture stamp (`catalog/capture_state.rs`, no stamp = raw `MAX`), never a half-written day — a new writer of a day's history rows writes it atomically or stamps it only once whole; computed once per `(game, window)` per price epoch (+ `BODY_TTL`, kept as the backstop for an epoch that doesn't move on every instance) into a single-flight memo with every `min_price` floor's body, the latest slice + card metadata one shared per-game reference per epoch, never per request; 25 per mover list; closed params (six fixed windows × floors 1/5/20/100, else 422); singles off `catalog_cards` (no folded ★), movers the finish that moved most, aggregates one primary finish; an item released after the baseline (printing's/product's date, else its set's — riding the shared reference) and a per-finish implausible pair (lower < 10¢ and ≥ 500× apart) are dropped where pairs form (`rank::rank_series`), so absent from every list and count; each series' `total` (every item priced on the latest complete date, one copy each, no guards) is summed once per epoch on the shared reference — identical for every window and floor, unlike the compared `market`; same answer for every visitor.

**[Set stats](./docs/invariants.md#set-stats)**
- `/api/games/{game}/sets/{code}/stats` reads the set through `set_grid_query` and values it at `cheapest_single_cents` (cost = the missing-set totals for an empty collection, unpriced counted, never $0) — one narrow query, a pure fold; gameplay figures count distinct cards (`identity_key`), rarity/artists/cost printings, each named on the wire; an unsupported stat is empty/`null` and its section hidden; public catalog cache, same answer for every visitor, `SetResponse` untouched, no MCP tool.

**[Catalog statistics (almanac)](./docs/invariants.md#catalog-statistics-almanac)**
- `/api/games/{game}/stats/{timeline,records,color-pie,function-tags}` count only what `almanac/eligibility.rs` `classify` admits (one seam; joke sets are printings, never designs); a printing counts in its release year, a card (`oracle_id`) once in its first printing's year; `as_of` is the card sync's stored finish time, never the clock; one keyset-paged pass per price epoch into a per-game memo, same for every visitor; no data is `available: false` / `unavailable` / `null`, never zeros; function-tag stats read every mapping through the `OracleTags` `TagKind` seam (lands in, unlike the colour pie).

**[Commander landscape](./docs/invariants.md#commander-landscape)**
- `/api/games/{game}/stats/commander` counts a card iff `decks::can_lead_commander_deck` (the deck rules' own `can_lead`, never a type-line guess — its SQL `could_lead` is a sound prefilter that must widen with any new arm) accepts it and it is Commander-`legal` (banned / not-legal / unknown are side counts), once per `identity_key` over `catalog_cards`, all 32 identities in one order; unloaded EDHREC / Game Changers / combos are `available: false`, never zeros; one body per game per price epoch (+ `BODY_TTL`), single-flight, same for every visitor.

**[Reprint statistics](./docs/invariants.md#reprint-statistics)**
- `/api/games/{game}/stats/reprints`: a printing is a `catalog_cards` row (no folded ★) that isn't digital/oversized/token/emblem/art-series or in a token/memorabilia/minigame set, a card an `oracle_id` (none = its own sole printing), basic lands ranked apart; priced at the cheaper of regular/foil, unpriced counted apart (never $0); one keyset pass folded in Rust per price epoch (+ `BODY_TTL`), single-flight memo, same answer for every visitor.

**[Artist & art-tag stats](./docs/invariants.md#artist-and-art-tag-statistics)**
- `/api/games/{game}/stats/artists` counts `catalog_cards` printings only; a credit is split on ` & ` / ` // ` and each artist (keyed by name, never paired with `artist_ids`) gets the whole printing — exactly one recorded artist id keeps a ` & ` name whole, none or ≥ 2 split; every artist link is the exact-artist leaf `a="<name>"` (the name a whole run of the credit's ` & `/` // ` parts — never a substring; reads `artist` only, never `artist_ids`, so a one-id duo's half also finds the duo); artworks are `illustration_id`; folded once per catalog epoch (`default_cards` + `art_tags` ingest rows + the foil-★ fold fingerprint, 6 h TTL) from keyset walks, closed `sort` (else 422); art tags absent = `null`, never zeros; shares over tagged artworks only.

**[Comprehensive Rules](./docs/invariants.md#comprehensive-rules)**
- The vendored CR is Wizards' file byte-for-byte (BOM + CRLF, `.gitattributes`), never hand-edited — replaced only by `scripts/update-comprehensive-rules.sh` + the `VENDORED_EFFECTIVE_DATE` bump + `cargo test`; read only through `catalog::rules` (`lookup`/`search`/`contents` — REST, MCP and the keyword `rule` link, no second parser or matcher); every surface carries `effective_date` + `source`; lookups bounded (32 KiB subtree rule, 64 KiB cap test); same answer for every visitor.

**[SPA documents, SEO & sitemaps](./docs/invariants.md#spa-documents-seo-and-sitemaps)**
- With `WEB_ROOT` or `WEB_SHELL_URL`, every non-file, non-`/api` request is `handlers::spa::serve_document` (GET/HEAD, else its own 405 — real files too): a pure function of the URL (never cookies/`Authorization`/`Host`; absolute URLs from `PUBLIC_SITE_URL`); fail open (DB error, 3 s timeout, render cap of half the DB pool (1–16) → the plain shell, never a 5xx; no shell at all → 503 without the marker); not per-IP limited; an unknown path or a covered URL naming nothing = 404 shell + managed `noindex`, `no-store`; a missing file-like path a plain 404; every answer but the 503 carries `X-Tcglense-Document`, which both split-deploy Caddyfiles fall back on — keep them in step.
- `spa/routes.rs` `ROUTES` mirrors `web/src/router/index.ts` (test); `pages.rs`/`structured.rs` port `lib/pageMeta.ts`/`structuredData.ts`, pinned by the shared golden fixture (change the TS, `UPDATE_PAGE_META_GOLDEN=1`, port to Rust); the head is replaced, never duplicated (`data-managed="seo"` tags `seo.ts` adopts); SEO prices en-US; the `#app` summary only uses classes in the built CSS, no inline style.
- A URL-backed pager is an `<a href>` with `?page=` (a local-state pager passes `:linked="false"`); sitemap `<lastmod>` = `updated_at` for cards/products, the release date for sets/precons, omitted when future or garbage — never index `updated_at` for it.

**[Images, Secret Lair drops & ingest](./docs/invariants.md#images-secret-lair-drops-and-catalog-ingest)**
- Card images cache lazily; never add a bulk image path (the opt-in fingerprint build is the one exception); the optional `IMAGE_BUCKET_*` store is the same lazy cache made durable — written only on a live miss or stale hit, never by the fingerprint build, and every bucket failure fails open to the provider; a copy strictly older (`<`) than its URL's `?<epoch>` (`images::image_version`) is refreshed on a live view only, every attempt (success included) remembered under its own negative key (≤ 1 provider request per version per window; a failure serves the stale copy).
- SLD drop titles are a runtime overlay: the mirror origin scrapes, everyone else imports; persisted and reseeded at boot; `sld` is primary, secondary sets carry forward; the derivation gate hashes `sld` only.
- Card image slots are semantic sizes filled by the one `ImageUris::slot_*` mapping; extension, `Content-Type` and cache key come from the resolved URL, never the requested size; `size=png` falls back to `large`.
- Every Scryfall bulk field is optional: read through `BulkData::file_url`/`transfer_size` and `client::json_lines`; one `BulkCatalog` fetch per tick; a failed fetch writes no `ingest_state` error.
- The card-sync tick self-heals — keep all four legs (anchored schedule, deadline, snapshots before **and** after, keepalive lock); `record_completed` only when every pass succeeded; the TCGCSV backfill is gap-aware.
- A wholesale swap of an index-only-scanned table (both tag kinds, rulings, combos) is vacuumed by its writer right after the commit (`catalog::vacuum_analyze`, Postgres only, the swap committed synchronously) — autovacuum's one pass lands mid-load; a whole-mapping tag read is `scryfall::tags::walk_by_tag` (one row per tag), never a row-at-a-time walk.
- A pass that `UPDATE`s an index-only-scanned table after its post-rebuild/post-sync `VACUUM` re-`VACUUM`s it (the visibility map; autovacuum misses a sub-20% churn; tiny heap-read `precon_decks` is the exception) — `maintain_cards` stays after the tick's last `cards` writer.
- Tagger art and oracle tags are one `scryfall/tags/` engine over a `TagKind` (ingest, seed, search leaf, HTTP + MCP cores each written once) — a new tag kind is a kind, never a forked module.
- `SEED_DUMMY_DATA` is upsert-only; `jsonwebtoken` keeps exactly one crypto provider; `reqwest` has no overall timeout.

## Conventions

- **TS/Vue:** no semicolons, single quotes, 2-space indent, max 100 cols; `<script setup
  lang="ts">`, Pinia setup stores, `@/` → `src/`. Run `npm run format` then `npm run lint`.
- **Rust:** edition 2024; errors flow through `AppError`; `expect` only in `main.rs`
  startup. Add deps with `cargo add`.

## Environment variables

Full reference: `docs/operations.md`. Dev essentials: `JWT_SECRET` (required, ≥ 32 bytes;
`ALLOW_INSECURE_DEV_SECRET=true` for local dev) · `SEED_DUMMY_DATA=true` (offline dummy
catalog + the seeded e2e account; overrides syncing) · `RESEND_API_KEY` or the Cloudflare
Email Service pair (both unset = the email dev bypass).
