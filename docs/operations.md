# Operations: running, testing, CI, releases, deployment, env vars

This is the on-demand operations reference for TCGLense. `CLAUDE.md` is the
always-loaded core (a slim overview); this file holds the encyclopedic
detail on how to run the two apps locally, the full test/command matrix, the CI and
release pipelines, the Docker images and deployment topologies, the `scripts/` and
`deploy/` inventories, and the complete annotated environment-variable reference.
Read it when you need to run, test, ship, or deploy the app — or to look up exactly
what an env var does. It is self-contained for that scope.

## Running it

Two terminals (or `./scripts/dev.sh`, which runs both together — see the scripts
inventory below).

**API** (from `api/`):

```sh
cp .env.example .env      # first run only; edit JWT_SECRET
cargo run                 # serves http://localhost:8080, runs DB migrations on boot
```

The SQLite file is created automatically (`tcglense.db`, gitignored) and runs in **WAL
journal mode** with a ~20 MB per-connection page cache (`db.rs`) so reads and writes
don't block each other at the SQLite layer and hot pages stay resident in RAM; WAL adds
`tcglense.db-wal`/`-shm` sidecar files (also gitignored). Migrations run on every
startup via `Migrator::up`. The server **refuses to start without a real `JWT_SECRET`**
(≥ 32 bytes, and not the public dev constant). For local dev
without a secret, set `ALLOW_INSECURE_DEV_SECRET=true` to opt into a publicly-known
insecure secret (logged as a warning) — never set that outside local dev. The shipped
`.env.example` deliberately contains no placeholder secret; it opts into that known
local-development key with `ALLOW_INSECURE_DEV_SECRET=true`, so copying it works locally
without creating a copyable production credential. The server binds `127.0.0.1` by
default (set `HOST=0.0.0.0` for containers/LAN).

Use `GET /api/health` as the process-only liveness probe. Use `GET /api/ready` for
rollout/load-balancer readiness: it performs a database round-trip and returns a generic
`503 {"status":"unavailable"}` when storage cannot serve requests.

For a planned schema upgrade, set `MAINTENANCE_MODE=true` and restart first. The process
still connects and runs every pending migration, but skips background jobs; liveness
remains `200`, readiness returns `503 {"status":"maintenance"}`, and application or
combined-image requests return a non-cacheable maintenance `503`. The no-store
`GET /api/config` remains available so the SPA can show maintenance state on startup;
any maintenance-coded application response switches an already-open SPA too. There is
no timer poll; the config is rechecked when its tab becomes visible. Once the upgrade
is complete, set the flag back to `false` and restart. A fronting CDN can continue
serving an already-fresh cached public response, so purge it or enable an edge bypass
during a maintenance window when the public catalog must disappear immediately.
An ingress that must keep serving that maintenance response needs a routing/liveness
check on `/api/health` while monitoring `/api/ready` separately; otherwise the deliberate
readiness `503` removes the only maintenance instance. The App Platform spec uses this
split. The shipped Compose manifests pass `MAINTENANCE_MODE` through to the API container.

> **Editing `api/.env` — quote any value containing spaces.** This includes the
> User-Agent strings sent to Scryfall / TCGCSV / Moxfield and the `EMAIL_FROM` address.
> Format a User-Agent as a quoted `product/version (+contact)` string, e.g.
> `SCRYFALL_USER_AGENT="TCGLense/0.1 (+https://github.com/you/app)"`. An unquoted space
> is a parse error that makes the env loader **silently skip every variable defined
> after it** (they fall back to their defaults), which fails in confusing ways — e.g.
> card sync quietly falling back to the dataset mirror instead of the source you set.

**Optional Postgres.** Point `DATABASE_URL` at a `postgres://…` URL and the same
`Database::connect` picks the Postgres driver at runtime (both `sqlx-sqlite` and
`sqlx-postgres` are compiled in — no cargo feature). Migrations run on boot against
either backend (the two backend-coupled migrations, m001's case-insensitive email index
and m017's nullable `password_hash`, branch on `manager.get_database_backend()`).
Postgres pool sizing comes from `DB_MAX_CONNECTIONS`/`DB_MIN_CONNECTIONS`/
`DB_CONNECT_TIMEOUT_SECS`/`DB_ACQUIRE_TIMEOUT_SECS` (defaults 10/1/15/30 — min 1 keeps
one connection warm so the first post-idle request skips connect latency); SQLite stays
single-connection with WAL + the REGEXP function. The startup log line reports the
selected backend. SQLite remains the default — nothing to install. (`deploy/docker-compose.yml`
brings up Postgres + Redis for local parity / the gated integration tests.)

**Web** (from `web/`):

```sh
npm install               # first run only
npm run dev               # serves http://localhost:5173
```

The frontend calls **relative `/api/...` URLs** (routed through the Vite proxy in
dev, same-origin in prod). Set `VITE_API_URL` only when the API lives on a
different origin. The API's CORS layer deliberately allows the `:5173` origin **with
credentials**, so the httpOnly refresh cookie also flows on *direct* cross-origin
calls (e.g. `VITE_API_URL` pointed straight at `:8080`) — the Vite proxy merely makes
dev same-origin; don't "tighten" that allowance away. That proxy also carries the play
tool's WebSocket (`/api/tools/{game}/play/rooms/{code}/ws`), which needs `ws: true` on
the `/api` proxy entry in `web/vite.config.ts` — without it http-proxy silently drops
the Upgrade handshake and every table fails to connect in dev. Any reverse proxy in
front of the API in production must forward the upgrade for the same reason.

## Commands

**API** (run from `api/`):

| Command | Purpose |
|---------|---------|
| `cargo run` | Run the server (migrations included) |
| `cargo check` | Fast type/borrow check |
| `cargo test` | The full default suite: unit tests + the 19 in-process HTTP security suites; as a side effect it **regenerates the ts-rs wire types** in `web/src/lib/api/generated/` |
| `cargo build --release` | Optimized build |
| `cargo clippy` | Lints |

**Web** (run from `web/`):

| Command | Purpose |
|---------|---------|
| `npm run dev` | Dev server with HMR (Vite, `:5173`) |
| `npm run build` | Type-check + production build (`run-p type-check build-only`) |
| `npm run build-only` | `vite build` only (no type-check) |
| `npm run build:app` / `npm run cap:sync` | The mobile app's build, and that build copied into the native projects (needs `VITE_API_URL`; [`mobile-app.md`](./mobile-app.md#building)) |
| `npm run preview` | Serve the production build locally (`vite preview`, `:4173`) |
| `npm run type-check` | `vue-tsc --build` only |
| `npm run lint` | oxlint + eslint (both `--fix`; `run-s lint:oxlint lint:eslint`) |
| `npm run format` | oxfmt over `src/` |
| `npm run test:unit` | Vitest |
| `npm run test:e2e` | Playwright (needs the app built/served + the API running — see below) |

Before calling a change done, run `cargo check`/`cargo test` for `api/` work and
`npm run type-check && npm run lint && npm run test:unit -- --run` for `web/` work.

## Continuous integration

`.github/workflows/ci.yml` runs on every push to `main`, every pull request, and manual
`workflow_dispatch`. A newer push to the same branch/PR cancels the in-flight run
(`concurrency` group, `cancel-in-progress: true`); the workflow has `contents: read`
permission only. Four independent jobs:

| Job | Runs from | What it does |
|-----|-----------|--------------|
| `backend-tests` | `api/` | `cargo test --locked` (the default in-memory SQLite suite), then a **ts-rs drift check**: `cargo test` regenerates `web/src/lib/api/generated/` from the Rust DTOs, so the job fails if `git status --porcelain -- web/src/lib/api/generated` is non-empty (the API contract drifted — run `cargo test` in `api/` and commit the regenerated files) |
| `postgres-redis-tests` | `api/` | `cargo test --locked -- --ignored --skip live_bulk_catalog --skip live_spellbook_export` — the `#[ignore]`-gated **service** tests (the `src/integration_pg.rs` Postgres suite + `ratelimit/backend.rs`'s Redis suite; the two skipped names are the manual network canaries against Scryfall and Commander Spellbook), pointed at service containers via `TCGLENSE_TEST_POSTGRES_URL`/`TCGLENSE_TEST_REDIS_URL`. Service containers: `postgres:17` (user/pw/db all `postgres`, `:5432`) and `redis:7` (`:6379`), both health-checked. Both are pulled from Docker Hub **logged in** with the `DOCKERHUB_USERNAME`/`DOCKERHUB_TOKEN` repo secrets (`credentials:` on each service) — an anonymous pull is rate-limited per source IP and GitHub's runners share theirs, which has failed this job at "Initialize containers" before any test ran; with the secrets unset (a fork, or a PR from one) the runner skips the login and pulls anonymously. A secret that is set but **wrong** (a rotated, revoked or expired token) fails the job at "Initialize containers" with "Docker login … failed" — there is no anonymous fallback, so rotate the secret (`release.yml` shares it). The ts-rs export only fires for the non-ignored DTO tests (which this job doesn't run), so that drift check stays owned by `backend-tests` |
| `web-unit-tests` | `web/` | Node 24 + `npm ci`, then `npm run type-check` and `npm run test:unit -- --run` (Vitest) |
| `e2e-tests` | repo root | Playwright — see the build/run detail below |

Rust jobs use `dtolnay/rust-toolchain@stable` + `Swatinem/rust-cache@v2` (workspace
`api`). Node jobs use `actions/setup-node@v5` (Node 24, npm cache keyed on
`web/package-lock.json`).

**The e2e job** builds and runs a real API so the SPA talks to a live backend serving
the deterministic offline dummy catalog (no Scryfall network calls):

1. `cargo build --locked` in `api/` (debug binary).
2. `npm ci`, `npx playwright install --with-deps`, `npm run build` in `web/`.
3. Starts the API in the background with the offline dummy catalog and waits (up to 60s,
   polling `/api/health`) for it to be healthy, failing fast with the API log if the
   process exits early. Env: `JWT_SECRET=<throwaway ≥32-byte constant>`,
   `SEED_DUMMY_DATA=true`, `SYNC_ON_STARTUP=false`, `SIGNUPS_ENABLED=true`,
   `ALLOW_INSECURE_DEV_AUTH=true`,
   `DATABASE_URL=sqlite://$RUNNER_TEMP/tcglense-ci.db?mode=rwc`,
   `DATA_DIR=$RUNNER_TEMP/api-data`, `HOST=127.0.0.1`, `PORT=8080`, `RUST_LOG=warn`.
4. `npm run test:e2e` with `CI=true`. Playwright's own `webServer` config serves the
   **built SPA** via `npm run preview` on `:4173` (which proxies `/api` to the API on
   `:8080`); on CI Playwright retries failed tests twice and runs 1 worker,
   headless, against all three browsers (chromium/firefox/webkit).

`.github/workflows/mobile.yml` is separate: on changes to the web app it builds the mobile app's
Android debug APK and uploads it (no secrets, no signing — [`mobile-app.md`](./mobile-app.md#building)).

The Playwright HTML report is uploaded as an artifact whenever the job isn't cancelled;
the API log is uploaded on failure (both 7-day retention).

### Running the e2e tests locally

`web/playwright.config.ts`'s `webServer` starts **only the web server** — `npm run dev`
(`:5173`) locally, `npm run preview` (`:4173`) on CI (`CI` env set). It does **not**
start the API. So a local `npm run test:e2e` needs the API running separately, seeded
with the offline dummy catalog:

```sh
# terminal 1 (from api/):
JWT_SECRET=dev-secret-please-change-0123456789abcdef \
SIGNUPS_ENABLED=true ALLOW_INSECURE_DEV_AUTH=true \
SEED_DUMMY_DATA=true SYNC_ON_STARTUP=false cargo run

# terminal 2 (from web/):
npm run test:e2e
```

The specs probe `/api/ready` first and **silently skip** if the API is unreachable
rather than failing (the `apiReachable()` guard in `web/e2e/security.spec.ts`), so a
bare `npm run test:e2e` with no API doesn't red-fail — it just skips the API-dependent
tests, and the suite can "pass" without testing anything. Probe **readiness, never
`/api/health`**: liveness answers the moment the listener binds and stays up through the
boot-migration window, while the startup gate still answers every other route with a
maintenance `503` — gating on it makes the first specs fail on a 503 instead of skipping.
`SEED_DUMMY_DATA` also seeds a verified dev account, **`e2e@tcglense.test` /
`password123`** (`api/src/tasks.rs`), used by the session/login flows; the dummy seed
(catalog, then that account) runs *after* the gate opens, so "fully booted" is a
successful seeded login — that's what CI waits for.

Spec files under `web/e2e/` (among them):
- `security.spec.ts` — the security e2e suite: the httpOnly + SameSite refresh cookie,
  generic (non-enumerable) login failures, bearer-protected routes, malformed-body
  handling, and that the access token never reaches JS-readable storage. Registration is
  driven through the **no-email bypass** (the API runs with no email provider, so
  `register` returns the completion token in its response body and the test spends it on
  `complete-registration`); the emailed-link path + login's verification gate are covered
  by the Rust security tests (mail sink), not here.
- `vue.spec.ts` — the public welcome page renders for everyone; unauthenticated visitors
  are redirected off protected pages to `/login?redirect=…`.
- `binders.spec.ts` — the binder form's Rows/Columns steppers (and the dialog) never move
  as the page layout is stepped from 1 × 1 to 6 × 6 and back; signs in as the seeded
  account, so it skips without `SEED_DUMMY_DATA`.

## Docker images & releases

One multi-stage [`Dockerfile`](../Dockerfile) at the repo root builds **three**
images via named targets (shared `web-builder` [node → `web/dist`] and `api-builder`
[`cargo build --release --locked`; the Rust stage installs `cmake` + `nasm` for
`aws-lc-sys`, everything else — bundled SQLite, the RustCrypto stack — is vendored;
the runtime is `debian:bookworm-slim` + `ca-certificates` + `tini`, non-root, `/data`
volume] stages):

| Target | Image | What it is |
|--------|-------|------------|
| `api` | `tcglense-api` | the Rust API only (serves `/api`) |
| `web` | `tcglense-web` | the built SPA served by Caddy (`deploy/web.Caddyfile`: static files + `/api` reverse-proxy to `{$API_UPSTREAM:api:8080}`, page documents forwarded to the API with a local `index.html` fallback) |
| `combined` | `tcglense` | the API **and** SPA in one process — the API serves the SPA from `WEB_ROOT=/srv/web` (see the `WEB_ROOT` config field + the `fallback_service` in `router.rs`) |

The **SPA fallback** is the one code seam the combined image needs: with `WEB_ROOT` set,
`build_router` adds a `tower-http` `ServeDir` (with `append_index_html_on_directories(false)`)
that serves a real file directly and hands every other non-`/api` request to the page-document
handler (`handlers::spa::serve_document`): a covered catalog page is the shell with its own
head tags + a summary (**200**), any other SPA route the shell as built (**200**), a path the
SPA has no route for — or a catalog URL naming nothing — the shell + `noindex` with a real
**404**, and a missing file-like path a plain-text 404 (wire contract: `docs/api-contracts.md`
§ Page documents; rules: `docs/invariants.md` § SPA documents, SEO and sitemaps). With
`WEB_SHELL_URL` instead (split deploys) the handler is the whole fallback and fetches the
shell from the web container. A lowest-priority `/api/{*rest}` catch-all keeps an *unknown*
API path a JSON 404 (registered routes + their handler 404s still win). Neither set leaves the
API `/api`-only (plus the root sitemaps/discovery documents). Pinned by the
`security_tests::web_root` and `security_tests::spa_html` suites.

**Release CD** (`.github/workflows/release.yml`): `on: release: published` (+ manual
`workflow_dispatch` with an optional `ref` input, tagged `:edge`) builds all three
images in a matrix (`fail-fast: false`) and pushes them to **GHCR** (`ghcr.io/pnrxa/…`,
via the built-in `GITHUB_TOKEN` — needs `packages: write`) and, when the
`DOCKERHUB_USERNAME`/`DOCKERHUB_TOKEN` repo secrets are set, **Docker Hub**
(`docker.io/pnrxa/…`; `DOCKERHUB_TOKEN` is a Docker Hub **access token** created at
[hub.docker.com/settings/security](https://hub.docker.com/settings/security), not the
account password; the Docker Hub push is gated on the secrets' presence — resolved
into a job step so GHCR-only works out of the box; the first GHCR push creates each
package **private** — make it Public once, per package, to allow anonymous pulls).
`docker/metadata-action` derives the image tags: for a release `vX.Y.Z`, the exact git
tag (`vX.Y.Z`) plus the semver-normalized `X.Y.Z` + `X.Y`, and `latest` only on a
**non-pre-release** release; a manual `workflow_dispatch` is tagged `:edge`. Builds are
`linux/amd64` only (multi-arch is future work — Rust under QEMU is slow). Per-target
layer caching in the GitHub Actions cache (`combined` also reads the `api`/`web` scopes
so it can reuse shared builder stages across runs). Optional build-time public web
config comes from the repo **variable** `VITE_SITE_URL`
(`VITE_API_URL` is baked empty → relative `/api`). The Turnstile site key is no
longer baked in — it's the API's runtime `TURNSTILE_SITE_KEY`, served via
`GET /api/config`.

Two compose files run the published images: `deploy/docker-compose.homelab.yml` (the
combined image + SQLite, one container) and `deploy/docker-compose.prod.yml` (the full
split: edge Caddy [`deploy/edge.Caddyfile`] + web + api + Postgres + Redis).

**Cutting a release:** `./scripts/release.sh [--yes] [VERSION]` bumps the version in
`api/Cargo.toml` (+ `Cargo.lock` via `cargo update -p tcglense-api`) and
`web/package.json` (+ lock via `npm version`), commits it on a `chore/release-vX.Y.Z`
branch, opens + merges the PR into the protected `main`, tags `vX.Y.Z` on the merge
commit, and `gh release create`s the GitHub Release that triggers the workflow. Without a
`VERSION` it prompts (so it needs a terminal); `--yes VERSION` is the non-interactive form:
no confirmation, the "not on main" question becomes a hard error, and stdin is never read
(`--yes` without a version, or a run without `--yes` and without a terminal, is refused up
front with a usage message rather than dying silently at a prompt). The tag goes on the
release PR's merge commit **by its SHA** (read back from GitHub), never on "whatever
`main` is after the merge" — another PR may land in between. `gh pr merge` fails outright
while required checks are pending, so the merge step retries for a window set by
`RELEASE_MERGE_ATTEMPTS` × `RELEASE_MERGE_INTERVAL` seconds (default 6 × 3s — enough to
let mergeability compute; raise it if `main` requires checks, or merge the PR in the UI
and follow the finish-by-hand instructions the script prints). Prerequisites: a clean
working tree, and `git`/`cargo`/`npm`/`gh` on `PATH` with `gh` authenticated. The workflow
file must already be on the default branch for the release to fire it, so land it on
`main` before the first release.

**Cutting a release from GitHub Actions** (`.github/workflows/release-cut.yml`, "Cut
release"): Actions → Cut release → Run workflow on `main` with the version. It runs the
same script in `--yes` mode — one release procedure, two ways to start it. It needs the
repo secret **`GH_PAT`**: a *fine-grained* personal access token scoped to this
repository with **Contents: read and write** (push the branch + tag, create the Release,
delete the merged branch) and **Pull requests: read and write** (open + merge the PR);
Metadata: read is added automatically. Nothing else — no Workflows (the bump touches no
workflow file), no Packages (the image push runs under `release.yml`'s own token), no
Actions. It can't use the built-in `GITHUB_TOKEN`: events caused by that token never
trigger other workflows, so the published Release would not fire "Release images". The
PAT acts as its owner, so `main`'s branch protection applies exactly as it does locally.
The release PR gets a CI run on either path (a laptop's `gh` is a user token too); the
difference is that on a runner nobody can merge it in the UI once the checks pass, so the
workflow gives the merge step a ~30-minute window (120 × 15s via the script's
`RELEASE_MERGE_ATTEMPTS`/`RELEASE_MERGE_INTERVAL` knobs) in case `main` requires them.
The job runs its toolchain-setup actions *before* the checkout, so no third-party action
executes on a filesystem holding the PAT, and it is gated `if: github.ref ==
'refs/heads/main'`. That gate and the script's own off-main refusal are ergonomics, not a
security boundary — a dispatch runs the workflow file and the script *from the selected
ref*, and anyone with write access can dispatch — so if the repo ever has a second
writer, create a `release` environment restricted to `main`, move `GH_PAT` (and, for the
same reason, `release.yml`'s Docker Hub + DigitalOcean secrets) into it, and add
`environment: release` to the jobs. `ci.yml`'s `postgres-redis-tests` job also reads the
Docker Hub secrets (to pull its service images logged in) and runs on every PR, so it
can't join that environment: before moving them, give CI its own **read-only** Docker Hub
access token as repo-level secrets and point the job's `credentials:` at it — otherwise
its secrets resolve empty and the pulls silently go back to anonymous. Fine-grained tokens expire: an expired or revoked
`GH_PAT` fails the **Checkout** step ("Invalid username or token"), or the Cut step with
"gh is not authenticated" — either means rotate the secret. If a run dies midway, the
script's recovery message in the job log says which of branch / merge / tag / Release is
done and how to finish or unwind by hand; a merge-wait timeout in particular leaves the
bump PR open and still good — merge it in the UI and finish with the tag + Release
commands the log prints (re-dispatching the same version after a hand-merge is refused
with the same instructions, since the bump is already on `main`).

## scripts/ inventory

Repo-root `scripts/`:

| Script | What it does |
|--------|--------------|
| `scripts/release.sh` | Cut a release: take the version (argument, else prompt), bump it in `api/Cargo.toml` (+ `Cargo.lock`) and `web/package.json` (+ `package-lock.json`), commit on a release branch, open + merge the PR into `main`, tag `vX.Y.Z` on the merge commit, and publish the GitHub Release that fires the "Release images" workflow. Run from anywhere; needs a clean tree + authenticated `gh`. `--yes` is the non-interactive form the "Cut release" workflow (`.github/workflows/release-cut.yml`) runs with a PAT |
| `scripts/update-comprehensive-rules.sh` | Update the vendored Magic Comprehensive Rules (`api/src/catalog/rules/mtg/comprehensive-rules.txt`): fetch `https://magic.wizards.com/en/rules`, find the dated `MagicCompRules YYYYMMDD.txt` link (its literal space sent as `%20`), download it **verbatim** over the vendored file and print the old → new effective date (or "Already current"). Needs only `curl`. See [Updating the Comprehensive Rules](#updating-the-comprehensive-rules) |
| `scripts/dev.sh` | Run both dev servers together — API (`api/`, `cargo run`, `:8080`) + web (`web/`, `npm run dev`, `:5173`) — streaming both to one terminal (colors/HMR intact). Ctrl+C stops both; if either exits, the other is torn down |

`api/scripts/`:

| Script | What it does |
|--------|--------------|
| `api/scripts/gen-sld-drops.mjs` | Regenerate `api/src/scryfall/sld_drops.json` — the committed snapshot of Scryfall's curated Secret Lair section titles (they aren't in the bulk card API; only a set's gallery page carries them): the `sld` drops and The Zeta Set's (`slz`) three print treatments, one gallery per set in the script's `SETS` (mirrors `sld_scrape::GALLERY_SETS`). Node 18+ (global `fetch`), no npm deps: `node api/scripts/gen-sld-drops.mjs` re-scrapes every set; `node api/scripts/gen-sld-drops.mjs slz` re-scrapes only the named set(s) and keeps the others' committed entries verbatim (a full `sld` regen moves hundreds of drops, and a few tests pin its seeded order) |
| `api/scripts/bench/` | Benchmark the public read endpoints and compare two runs (Python 3, stdlib only). `bench.py BASE_URL out.jsonl [--rate 3] [--gap 0] [--phases B,A,D,C] [--seed N]` replays a fixed matrix one request at a time — the card listing under every sort, ~95 search filters, filter × sort, and every non-listing read — each at page 1 plus **random deeper pages with a jittered `page_size`**, so neither the CDN nor a warm cache answers it; the same `--seed` replays the same requests. Against a real deployment keep `--rate 3` (the public catalog limit is 300/min per IP) and expect the unindexed shapes to hold a connection for seconds. For the *why*, run it against a local API on a local Postgres that logs every plan (`auto_explain` plus `log_line_prefix = '%m [%p] '` and `log_timezone = 'UTC'` — the settings in `plans.py`'s header; pull the real catalog from the mirror first): `plans.py PG_LOG out.jsonl plans.jsonl` joins each request to the statements it ran and their **buffers** (shared hit + read — the hardware-independent cost; a small I/O-bound Postgres tracks it far more closely than local milliseconds) and exits with an error if no plan parses, `summary.py plans.jsonl A|B|C|Cs|D` tabulates a run, and `compare.py base.jsonl new.jsonl` matches requests by tag, path and params and reports per-family buffer/time ratios (over the requests that answered 200 in both runs) **and every result mismatch — a request present in only one run, a status that changed, or a `total` / body size that changed** — a rewrite that is only faster must report zero |

`web/scripts/`:

| Script | What it does |
|--------|--------------|
| `web/scripts/gen-og-image.mjs` | Regenerate `web/public/og-image.png` — the branded 1200×630 social/link-unfurl banner used as the site-wide default OG/Twitter image (card pages override it with card art). Rendered from an inline HTML/SVG template via Playwright's bundled Chromium and screenshotted at exactly 1200×630, so the committed PNG is reproducible without a design tool. Re-run after a brand/wordmark/tagline change |
| `web/scripts/sync-ios-version.mjs` | Copies `web/package.json`'s version into the Xcode project. Run by `npm run cap:sync` — see [`mobile-app.md`](./mobile-app.md#building) |
| `web/scripts/gen-favicons.mjs` | Regenerate the raster favicon assets (`favicon.ico`, `apple-touch-icon.png`, `icon-192.png`, `icon-512.png`, and the manifest's `icon-maskable-192.png` / `icon-maskable-512.png`) from the one hand-authored source `web/public/favicon.svg`, so a brand tweak only needs editing the SVG + re-running this. Each PNG is rendered from the SVG via Playwright's bundled Chromium at its exact size, transparent corners preserved (the maskable pair is instead full-bleed with the mark scaled into the 40%-radius safe zone); `favicon.ico` is assembled from the 16px + 32px PNGs |

Both `web/scripts/*` require the Playwright browsers installed
(`npx playwright install chromium`).

### Updating the Comprehensive Rules

The rules served at `/api/games/mtg/rules` are a committed copy of Wizards' text file, not a
sync (`docs/tradeoffs.md` § Comprehensive Rules). When Wizards publishes a new one (the rules
page links a new dated `.txt`, usually around a set release):

1. `./scripts/update-comprehensive-rules.sh` — downloads it over
   `api/src/catalog/rules/mtg/comprehensive-rules.txt` and prints `old -> new` effective date.
   Never hand-edit the file: it stays byte-for-byte what Wizards publishes.
2. Bump `VENDORED_EFFECTIVE_DATE` in `api/src/catalog/rules/mtg.rs` to the new effective
   date (ISO `YYYY-MM-DD`) — the one deliberate date pin every Rust test reads; a test checks
   it against the file's own "effective as of" line, so forgetting it fails loudly.
3. `cd api && cargo test` — the parser tests in `catalog/rules/mtg.rs` pin what the file must
   still contain (unique numbers, all nine sections, every parent before its children, the
   known continuation paragraphs, no unsplit example or number line, one glossary term per
   block, the effective date, every lookup under its byte cap) and `catalog/keywords` the
   keyword → rule link rate; ts-rs regenerates nothing unless a DTO changed. A structural
   failure names what to read in the file — the parser never errors, so these tests are what
   notice a shape it would silently mis-read. Some tests name specific rules (`702.19`
   Trample, `613` layers, `704` state-based actions, `603`/`602` for the plural fold); a
   renumbering that moves one is a test to update, not a parser bug — check the CR's own
   change notes.
4. Review the diff (`git diff --stat` — expect the `.txt`, the `VENDORED_EFFECTIVE_DATE` line
   in `catalog/rules/mtg.rs`, and any test naming a renumbered rule), then open a PR. The new
   text ships with the next release.

### Updating the Commander bracket rules

The estimated Commander bracket (`api/src/handlers/decks/analysis/bracket.rs`) encodes one
revision of Wizards' bracket definitions, hand-translated — there is no file to vendor and
no sync. Wizards has scheduled check-ins on 2027-03-08, 2027-06-21, 2027-10-04 and 2027-12-13
(plus any unscheduled change); after each, read the announcement and, if the brackets moved:

1. Edit `bracket.rs`: the `LADDER` labels/descriptions, the `SIGNALS` descriptions, the
   thresholds (`BRACKET_THREE_GAME_CHANGERS`, `BRACKET_FOUR_GAME_CHANGERS`) and verdict in
   `estimate_bracket`, the reason sentences, `caveats`, `exhibition_possible`, the module doc
   and the unit tests. Keep the four categories and the floor contract unless the change is
   deliberate (`docs/invariants.md` § Decks, `docs/tradeoffs.md`).
2. If a category's *definition* changed (what counts as mass land denial, an extra turn, a
   tutor), update its grammar in `analysis/signals/bracket.rs` and its tests. Game Changers
   themselves need nothing: the `game_changer` flag refreshes with the daily card sync.
   **On every revision**, definition change or not, re-check the comments in
   `analysis/signals/bracket.rs` and `analysis/signals/mod.rs` that say which rungs forbid
   each category (and which categories the ladder is written in terms of).
3. Bump `BRACKET_RULES_AS_OF` (ISO date of the announcement) **and** `BRACKET_RULES_SOURCE`
   (its URL) in `bracket.rs` — they ride every estimate as `rules_as_of`/`rules_source`. They
   name Wizards' announcement, so they move only with an upstream revision: a rewording of
   our own descriptions or caveats with no upstream change does not bump them.
4. Update the copy that restates the ladder: MCP's `BRACKET_NOTE` and bracket field docs
   (`mcp/tools/deck_analysis/project.rs`), the `get_deck_analysis` description
   (`mcp/tools/deck_analysis.rs`), `web/src/lib/bracket.ts` (`ESTIMATABLE_BRACKETS`) and the
   comments in `web/src/components/decks/DeckBracket.vue`, the home page demo chip
   (`web/src/components/home/DeckOverviewDemo.vue`), the web specs' fixtures, and the docs
   (`docs/invariants.md`, `docs/api-contracts.md`, `docs/tradeoffs.md`, the bracket.rs and
   `lib/bracket.ts` entries in `docs/architecture.md`, the Decks one-liner in `AGENTS.md`).
5. Update the security tests that pin the ladder: `api/src/security_tests/deck_analysis.rs`
   (the bracket-2 label and the `rules_as_of` literal) and
   `api/src/security_tests/mcp_deck_analysis.rs` (the bracket range).
6. `cd api && cargo test` (regenerates `web/src/lib/api/generated/` only if a DTO changed),
   then the web checks, then open a PR.

## deploy/ inventory

| File | What it is |
|------|------------|
| `deploy/docker-compose.yml` | Local Postgres + Redis for optional-backend development and the gated integration tests (`cargo test -- --ignored` from `api/`). Not used by the default SQLite dev flow |
| `deploy/docker-compose.homelab.yml` | Homelab stack: the single `combined` image + SQLite in one container (API serves `/api` **and** the SPA via `WEB_ROOT`); DB + cached images persist in the `tcglense_data` volume. `JWT_SECRET` is required and signups default closed; a trusted local-only no-email setup must explicitly set both `SIGNUPS_ENABLED=true` and `ALLOW_INSECURE_DEV_AUTH=true`. Put a reverse proxy in front for HTTPS + set `COOKIE_SECURE=true` + `PUBLIC_SITE_URL`. Pin a release with `IMAGE_TAG=vX.Y.Z` (defaults `:latest`) |
| `deploy/docker-compose.prod.yml` | Production split stack: edge Caddy terminates TLS and routes API/sitemaps directly to `api`, with all other traffic going to `web` (SPA; the API sets `WEB_SHELL_URL: http://web/index.html` so `web` can forward page documents to it); the API uses Postgres (`db`) + Redis (`cache`). Compose requires `SITE_ADDRESS`, `JWT_SECRET`, `POSTGRES_PASSWORD`, an email provider (Resend or the Cloudflare Email Service pair) + verified `EMAIL_FROM`, and both Turnstile keys; signups still default closed until the launch checklist passes. Images from GHCR, pin with `IMAGE_TAG` |
| `deploy/docker-compose.do.yml` + `deploy/do.Caddyfile` + `deploy/do.env.example` | Managed-cloud stack for the DigitalOcean + Upstash + Cloudflare deploy: one Droplet runs Caddy + the `combined` image, backed by DO Managed Postgres (private VPC, `?sslmode=require`) and Upstash Redis (`rediss://`), fronted by a free Cloudflare CDN. The Caddyfile terminates origin TLS (Cloudflare Origin cert) and rewrites `X-Forwarded-For` from `CF-Connecting-IP`. Full walkthrough: [`deploy-digitalocean.md`](./deploy-digitalocean.md) |
| `.do/app.yaml` | DigitalOcean **App Platform** (PaaS) spec: one `combined`-image instance + DO Managed Postgres, **no Redis, single instance**. Ephemeral disk ⇒ `CDN_MODE=true` (Cloudflare holds the images), plus an optional Spaces image bucket (`IMAGE_BUCKET_*`, commented out until its keys exist — all-or-nothing). The release workflow's `deploy-app-platform` job auto-redeploys it on a published Release when `DIGITALOCEAN_ACCESS_TOKEN` + `DIGITALOCEAN_APP_ID` secrets are set. Walkthrough (incl. the per-IP rate-limit caveat): [`deploy-app-platform.md`](./deploy-app-platform.md) |
| `deploy/web.Caddyfile` | Caddy config baked into the `tcglense-web` image: serve the built SPA's files + reverse-proxy `/api/*` (and the root sitemaps / discovery documents) to the API (upstream defaults to compose service `api:8080`, override with `API_UPSTREAM`); page documents (`/` and every path that isn't a file) go to the API without `Cookie`/`Authorization`, falling back to the local `index.html` with a `200` when the answer lacks `X-Tcglense-Document` or the API is down (needs the API's `WEB_SHELL_URL`). Terminate TLS in front of this container |
| `deploy/edge.Caddyfile` | Edge reverse proxy for the prod compose stack: terminates TLS for required `SITE_ADDRESS`, sends `/api/*`, `/sitemap.xml`, `/sitemaps/*` and the `/.well-known/oauth-*` + `/.well-known/openid-configuration*` discovery paths directly to the API, and sends the SPA to `web`. It **overwrites** (not appends) `X-Forwarded-For` on API requests so the API can safely key per-IP rate limiting on the real client (`TRUST_PROXY_HEADERS=true`) without spoofing |
| `deploy/Caddyfile` | Standalone single-origin production reverse proxy (Caddy ≥ 2.7): serves the built SPA's files **and** forwards `/api/*` to the Rust API on the same origin (keeps the httpOnly refresh cookie first-party); page documents go to the API with the same marker / down-API fallback to the local `index.html` as `web.Caddyfile` (set `WEB_ROOT=/srv/tcglense/web` — or `WEB_SHELL_URL` — in `api.env`). Auto-provisions HTTPS for a real domain. `caddy run --config deploy/Caddyfile` |
| `deploy/tcglense-api.service` | systemd unit for the API: copy to `/etc/systemd/system/`, adjust `User`/paths, `systemctl enable --now`. Production env (`JWT_SECRET`, `COOKIE_SECURE=true`, `HOST=127.0.0.1`, `DATABASE_URL`, …) supplied by the unit |

### Public API & edge caching (issue #284)

The public API is self-documenting: **`GET /api/openapi.json`** serves the OpenAPI
3.1 spec (public, CDN-cacheable). The SPA renders it as an interactive Scalar
reference at **`/docs`** (`DocsView.vue`), linked from the sidebar and the
footer and listed in the sitemap. Account holders authenticate
their collection/wish-list calls with an **API key** (`Authorization: Bearer tcgl_…`,
minted on the API & apps page, `/integrations`) — no new server env var or table config is required
beyond the migration that creates `api_keys` (runs on boot).

The origin already emits Cloudflare-honored cache headers on every public read (see
`docs/api-contracts.md` → *HTTP caching*). The Cloudflare **Cache Rules** themselves
are **not new** for this feature — they're documented in the [self-hosting
guide](./self-hosting.md#behind-a-cdn-cloudflare). Issue #284 adds only one small delta:
the public OpenAPI document. The guide's **Rule 1** (the "cache the public
catalog" rule) matches `/api/openapi.json`, so it's edge-cached like the rest of the
catalog. The interactive reference is an SPA route (`/docs`), served as static web
assets — no API cache rule applies. The **API-key routes need no change** — they live
under `/api/auth/*`, which the guide's **Rule 2** already bypasses (per-user, must never
be edge-cached), alongside `/api/collection/*` and `/api/wishlist/*`.

### Connecting an assistant (MCP)

With `MCP_ENABLED=true` (see the entry below) the instance serves a remote MCP endpoint at
**`{PUBLIC_SITE_URL}/api/mcp`**: an assistant can search and read the catalog (cards in
full, sets, preconstructed decks, sealed products with their price history and expected
value), read the user's card and sealed-product holdings with their analytics, decks, deck
folders, deck analysis (precons and public decks too), comparisons, needed cards and buy
lists (with a TCGplayer Mass Entry link), export them a page at a time, read other players'
public profiles, and list the user's price alerts; after the user confirms, it can add or
remove cards and sealed products in their collection or wish list, import into the
collection (replace mode included) or import a deck, add every card of a deck or precon to
their collection, create, copy, edit and delete their decks, deck sections and deck folders,
make the collection, wish list or a deck public or private, and create, change and delete
price alerts (never their Discord / Telegram / email delivery settings, which stay in the
app). It can also keep a game on the life counter — start it, manage its players and record
the result after the user confirms, change and undo life and counters as the user states
them — run the user's leagues and pods after they confirm (create and edit them, manage the
roster, draw a round, add, start or delete a table, read the standings) — and play a game against the user at the online table: the user opens a room in the
app and asks the assistant to join it by its invite code; the assistant takes a seat of its
own (never the user's), loads one of the user's decks or a precon, and plays its seat, waiting
for the user's moves with a bounded read — and until that game ends, the room is closed or the
assistant is out of the game (leaving the lobby doesn't count), the connection can't read the
decks loaded at the other seats, the user's included (precons excepted; the deck
seal; tools and wire shapes: `docs/api-contracts.md` § *MCP server*).

- **claude.ai / ChatGPT custom connectors:** add a custom connector with the URL
  `{PUBLIC_SITE_URL}/api/mcp` and nothing else. The client discovers the authorization
  server, registers itself and sends the user to the consent page; OAuth happens
  automatically. Allowing "changes" on that page grants write access; a read-only
  connection can search and read counts but not change them.
- **Claude Code with an API key** (mint a `read_write` key on the API & apps page):

  ```sh
  claude mcp add --transport http tcglense {PUBLIC_SITE_URL}/api/mcp \
    --header "Authorization: Bearer tcgl_…"
  ```

- **Claude Code with OAuth:** the same without the header —
  `claude mcp add --transport http tcglense {PUBLIC_SITE_URL}/api/mcp` — then authenticate
  from `/mcp` inside Claude Code.
- **Prompts and deck resources.** Besides its tools the server offers six ready-made
  workflows as *prompts* (upgrade a precon, tune a mana base, review, cheapen or finish a
  deck, game night) and the user's own decks as *resources* (`tcglense://deck/{deck_id}`, the
  same data as `get_deck`). Where a client supports them they appear as slash commands
  under the server's name or in an attach / "add from" menu; client support varies (at the
  time of writing Claude and Gemini CLI show them, ChatGPT does not), and everything they do
  is also reachable by just asking — the tools are the same.
- **Browser-based clients are not supported.** There is no CORS for `/api/mcp` or the OAuth
  endpoints beyond the app-wide Vite dev-origin allowance (`router::cors_layer`, which admits
  `http://localhost:5173` on every route; `CORS_ALLOWED_ORIGINS` doesn't apply to them), so an
  MCP client running in a web page on any real origin that calls them directly is blocked by the browser (the loopback-`Origin` allowance below does
  not change that). To debug with the **MCP Inspector**, use its CLI mode or its local proxy
  (which call the endpoint server-side), not a direct browser connection.

The API & apps page's (`/integrations`) "Connected apps" card shows the exact URL to use
(`mcp_url` from `GET /api/config`, built from `PUBLIC_SITE_URL`) — use that one even if the
site also answers on another hostname: hosted clients require it to match the resource metadata exactly.

The endpoint validates `Host` and `Origin` against `PUBLIC_SITE_URL` (DNS-rebinding
protection), so the reverse proxy must forward the **public `Host` header** (Caddy does by
default; with nginx, `proxy_set_header Host $host;`). A `403` from `/api/mcp` on an otherwise
working instance usually means `PUBLIC_SITE_URL` does not match the host clients use. It is a
`POST`-only, `Cache-Control: no-store` route, so no CDN cache rule is needed; a split deploy
must route `/api/mcp` to the API like the rest of `/api/*` and also proxy the
`/.well-known/oauth-*` documents (see `OAUTH_ENABLED`).

## Environment variables

- **API:** `DATABASE_URL` (default `sqlite://tcglense.db?mode=rwc`; the scheme selects
  the backend at runtime — `sqlite://` or `postgres://`, both drivers compiled in),
  `DB_MAX_CONNECTIONS` (10) / `DB_MIN_CONNECTIONS` (1) / `DB_CONNECT_TIMEOUT_SECS` (15) /
  `DB_ACQUIRE_TIMEOUT_SECS` (30) — Postgres connection-pool sizing, ignored on SQLite,
  `REDIS_URL` (unset; a `redis://` — or `rediss://` for TLS — URL backing the per-IP +
  per-user rate limiters — shared across instances when set, in-memory otherwise; fails
  open on outage; a secret if it embeds a password; `rediss://` TLS **is** supported
  (rustls with bundled Mozilla roots, so hosted providers like Upstash work over the
  public internet); requires **Redis 5.0+** — the limiter Lua script uses server `TIME` +
  `SET`, rejected by older Redis's script effect replication), `JWT_SECRET`
  (**required**, ≥ 32 bytes, not the dev constant), `ALLOW_INSECURE_DEV_SECRET`
  (false; opt-in to the insecure compiled-in secret for local dev only; refused for
  an internet-facing origin),
  `ACCESS_TOKEN_EXPIRY_MINUTES` (15), `REFRESH_TOKEN_EXPIRY_DAYS` (30),
  `COOKIE_SECURE` (false; must be true for an internet-facing origin or startup fails),
  `HOST` (`127.0.0.1`), `PORT` (8080),
  `MAINTENANCE_MODE` (`false`; planned-upgrade mode: migrations still run, background
  jobs stay off, liveness remains healthy, and readiness/application traffic return 503;
  restart or recreate the API container after changing it),
  `PUBLIC_SITE_URL` (`http://localhost:5173`; bare public SPA origin used for the sitemap
  `<loc>`s, every emailed link — completion/verify/reset — **and** the SPA's share links,
  invite links and canonical URLs (served to it as `/api/config`'s `public_site_url`; a loopback
  value counts as not configured there, and the SPA then uses the address the visitor is on),
  so set it to the real HTTPS origin in prod; credentials, paths, queries, and
  fragments are rejected),
  `MIN_APP_VERSION` (unset; the oldest packaged mobile app version this deployment supports,
  one to three dot-separated numbers such as `1.2.3` — anything else refuses to boot. Served as
  `/api/config`'s `min_app_version` so an older app can ask its user to update; the website
  ignores it and the API refuses no request on it),
  `CORS_ALLOWED_ORIGINS` (unset; comma-separated extra origins whose pages may call the REST
  API cross-origin, for the packaged mobile app: `capacitor://localhost,https://localhost`, plus
  `http://localhost` for an Android build using the `http` scheme. They never get
  `Access-Control-Allow-Credentials`, so the refresh cookie is useless to them, and they don't
  apply to `/api/mcp` or the OAuth client endpoints. Each entry must be spelled exactly as a
  browser sends it — `scheme://host[:port]`, lowercase, no trailing slash, path or default
  port — and `*`, `null` or anything else refuses to boot. Unset = the CORS headers cover the
  Vite dev origin only. Behind a CDN, keep `Origin` in the cache key (Cloudflare's default
  does). Why: `docs/tradeoffs.md` § Cross-origin access),
  `APP_AUTH_REDIRECT_URIS` (unset; comma-separated callbacks the packaged mobile app signs in
  through, e.g. `app.tcglense.mobile:/auth/callback`. Setting it turns the app sign-in on:
  `/cli-login` may send a one-time code to exactly these URIs, the exchange then answers the
  refresh token in the body, and `/api/auth/refresh` + `/api/auth/logout` read one from the body.
  Each entry is the app's own reverse-DNS scheme — two or more dot-separated lowercase labels —
  or a claimed `https://` link on a public host that isn't `PUBLIC_SITE_URL`'s, in normal form
  with no user, port, query, fragment, wildcard or escape; anything else refuses to boot. The
  app also needs `CORS_ALLOWED_ORIGINS`. Removing an entry stops codes in flight to it;
  unsetting it also stops the app's sessions from refreshing, without revoking them. A
  self-hosted server opts in with the app's callback here; nothing else names the hosted site.
  Why: `docs/tradeoffs.md` § App sign-in),
  `RUST_LOG` (`info`; at `info` the image proxy still warns on an abnormal upstream
  refusal — a Scryfall `4xx`, once per asset per 6h, with the edge headers and a body
  snippet — and on every transient failure with its full cause chain; the TCGplayer CDN's
  routine no-art `403`/`404` is debug-only),
  `SLOW_REQUEST_MS` (`1000`; one WARN line, `slow request`, for a request that takes at
  least this long to its response headers: method, route template, status, `elapsed_ms`, and
  `aborted=true` with no status when the client gave up first; `0` = off; long polls,
  `/api/mcp` and the play socket are left out — see `docs/invariants.md` § Request logging),
  `DATA_DIR` (`./data`; holds cached card images under
  `images/`), `WEB_ROOT` (unset; when set, the API also serves the built SPA static
  files from this dir, and every other non-`/api` path as a **page document** from its
  `index.html` — a covered catalog page with its own title/description/canonical/Open
  Graph/JSON-LD and a text summary, a real `404` + `noindex` for an unknown path or a
  catalog URL naming nothing (`handlers::spa`) — the single-process "combined" Docker image
  sets `WEB_ROOT=/srv/web`; a bare-metal install behind `deploy/Caddyfile` sets it to the
  same build Caddy serves, e.g. `/srv/tcglense/web`; unset = the API serves only `/api`,
  see `router.rs`), `WEB_SHELL_URL` (unset; for an API **without** `WEB_ROOT` — the split
  deployment — the URL of the built `index.html`, e.g. `http://web/index.html`
  (`docker-compose.prod.yml` sets exactly that): the API fetches it (3 s timeout, 1 MiB
  cap), keeps it 5 s and revalidates it (conditional GET), and serves page documents
  exactly as with `WEB_ROOT` for the requests the web container's Caddy forwards; with no
  shell it answers `503` and Caddy serves its own `index.html`. Must be an absolute
  `http(s)` URL with no credentials — anything else refuses to boot; ignored, with a
  warning, when `WEB_ROOT` is set. Documents build their absolute URLs from
  `PUBLIC_SITE_URL`, so set that to the real origin whenever either is on),
  `CDN_MODE` (`false`; when `true` the image/icon proxy skips the
  on-disk cache and only fetch-and-serves — for origins behind a caching CDN),
  `IMAGE_BUCKET_ENDPOINT` / `IMAGE_BUCKET_NAME` / `IMAGE_BUCKET_REGION` /
  `IMAGE_BUCKET_ACCESS_KEY_ID` / `IMAGE_BUCKET_SECRET_ACCESS_KEY` (all unset = off; set
  **all five or none** — a partial set refuses to boot, naming what's missing): an
  S3-compatible bucket (Spaces, R2, S3, MinIO) as the image cache's durable store,
  overriding the disk dir **and** `CDN_MODE` — each asset is fetched from the provider
  once per image version (a re-scanned card image is refreshed on its next view), and
  survives redeploys. The endpoint is a bare `https` origin (e.g.
  `https://nyc3.digitaloceanspaces.com`; `http` only on loopback; **not** the bucket's
  Origin Endpoint `https://<bucket>.<region>…`, refused at boot), the name a valid bucket
  name; both keys are redacted in logs. Give the key read+write (incl. list) on the bucket
  so a missing object answers `404`, not `403`. Bucket failures fail open to the provider
  with a warning at most once a minute — see `docs/api-contracts.md` § Image proxy.
  `IMAGE_BUCKET_PATH_STYLE` (`false` = virtual-hosted `<bucket>.<host>` URLs as
  Spaces/AWS/R2 use; `true` for MinIO-style `<host>/<bucket>` and any IP endpoint),
  `SCRYFALL_USER_AGENT` (descriptive UA Scryfall requires),
  `TCGCSV_USER_AGENT` (descriptive UA sent on **every** TCGCSV request — the daily
  sealed-product sweep and the historic price backfill; TCGCSV blocks generic
  UAs; defaults to the same fallback as the Scryfall UA),
  `PRICE_BACKFILL_ENABLED` (`false`; the TCGCSV historic price backfill is **opt-in** —
  set `true` to walk TCGCSV's daily archives and fill `card_price_history` +
  `product_price_history` for the days the daily snapshot missed. Gap-aware (issue
  #655): each boot it walks exactly the missing days inside the walkable window — a
  run with no gaps costs one `GROUP BY` per history table — and it never overwrites an
  existing `(card, date)` row, so an outage's gap days heal on the next boot. Filled
  days are USD-only (TCGCSV carries no eur/tix). Off by default because a first walk
  is slow and hits an external service), `PRICE_BACKFILL_DAYS` (`0` = every archive
  day since 2024-02-08; `N` = only the most recent `N` days — gap days outside the
  window are logged as unfillable, not filled),
  `MOXFIELD_USER_AGENT` (unset; the Moxfield-approved UA for collection URL imports —
  email support@moxfield.com to get one approved, and treat it as a secret),
  `RESEND_API_KEY` (unset; the Resend API key for registration-completion/verification/reset email — a
  secret; unset = email sending disabled unless Cloudflare is configured, messages logged instead),
  `CLOUDFLARE_EMAIL_API_TOKEN` + `CLOUDFLARE_ACCOUNT_ID` (both unset; the alternative
  [Cloudflare Email Service](https://developers.cloudflare.com/email-service/) provider — the
  token is a secret, the account id rides in the send URL. Set BOTH together or NEITHER, or the
  server refuses to boot. Configure only one provider; if Resend is also set it wins and these are
  ignored with a startup warning), `EMAIL_FROM`
  (`TCGLense <onboarding@resend.dev>`; the outbound From address, shared by both providers — Resend's
  shared onboarding sender only delivers to the account owner, so set a verified-domain
  sender in prod), `ALLOW_INSECURE_DEV_AUTH` (`false`; local-only opt-in required to
  enable signups without email, returning the completion token without mailbox proof;
  always rejected for an internet-facing origin),
  `TURNSTILE_SECRET_KEY` (unset; Cloudflare Turnstile secret for the auth-endpoint
  CAPTCHA — a secret; unset = CAPTCHA disabled/checks pass), `TURNSTILE_SITE_KEY`
  (unset; the **public** Turnstile site key the browser widget renders with —
  served to the SPA at runtime via `GET /api/config`, so the published web image
  needs no rebuild to change it. Pairs with `TURNSTILE_SECRET_KEY`: set both or
  neither, or the server refuses to boot. Siteverify must match both the widget's
  `auth` action and `PUBLIC_SITE_URL` hostname), `TRUST_PROXY_HEADERS`
  (`false`; trust `X-Forwarded-For`/`Forwarded` for the rate-limiter client IP —
  set `true` **only** behind a trusted proxy, else clients can spoof their IP),
  `RATE_LIMIT_ENABLED` (`true`; per-IP auth rate limiting — set `false` to defer to
  an upstream WAF; note the play tool's room socket is outside both HTTP limiters
  once it has upgraded and carries its own per-connection throttle, so this switch
  doesn't bound table traffic),
  `SIGNUPS_ENABLED` (`false`; set `true` to accept new-account registration — when
  false, `POST /api/auth/register` + `/complete-registration` return
  `403` while existing users keep signing in), `SIGNUPS_DISABLED_MESSAGE` (unset;
  the user-facing notice shown when signups are disabled — not a secret, served to
  the SPA via `GET /api/config`; unset = a generic message),
  `SYNC_ON_STARTUP` (`true`; import card data on boot — set `false` for offline
  dev/tests), `SYNC_INTERVAL_HOURS` (`24`; re-import cadence after the startup
  import, counted from the last completed sync's **start** — `0` disables the periodic
  refresh; only applies when `SYNC_ON_STARTUP` is on), `SYNC_TIME_UTC` (unset; `HH:MM`,
  24-hour UTC — run the sync at that time of day, plus every `SYNC_INTERVAL_HOURS` after it
  when that is below 24. The interval must divide 24; a malformed time or any other interval
  refuses to boot. A time missed while the server was down is caught up at the next boot.
  Unset, each instance keeps the hour it first synced at — there is no default hour, so
  self-hosts don't all reach the public mirror at once; if you set it, pick your own quiet
  time. Ignored, with a warning, when the interval is `0`), `SEED_DUMMY_DATA` (`false`; seed a deterministic offline dummy catalog
  instead of importing real data — **takes precedence** over `SYNC_ON_STARTUP`/
  `SYNC_INTERVAL_HOURS`, does no network sync, upsert-only so point it at a
  fresh/dedicated DB),
  `SYNC_FROM_UPSTREAM` (`false`; fetch the raw datasets straight from
  Scryfall/MTGJSON/TCGCSV — the mirror host's posture — instead of from the mirror at
  `DATASET_MIRROR_URL`; the daily currency/FX rate feed rides the same switch — a consumer
  pulls it from the mirror unless `SYNC_FROM_UPSTREAM=true` or this instance is itself the
  mirror origin (`MIRROR_ENABLED`)),
  `DATASET_MIRROR_URL` (`https://tcglense.com`; the TCGLense
  mirror a self-host reads datasets **and the currency-rate feed** from by default; trailing slash trimmed),
  `MIRROR_ENABLED` (`false`; serve the `/api/mirror/*` dataset endpoints so other
  instances can pull the datasets — cards, sealed data, Secret Lair titles, the scanner
  index, and the currency-rate feed — from this one — off by default so a self-host isn't
  an open proxy to the upstreams; the public mirror sets it with
  `SYNC_FROM_UPSTREAM=true`),
  `FINGERPRINT_BUILD_ENABLED` (`false`; build the visual-scanner fingerprint index on
  this instance — a `small`-size, hash-and-discard walk of the whole catalogue, the
  **one** sanctioned bulk image fetch (the image CDN isn't rate-limited; the shared
  8-way fetch cap is the only politeness bound). Off by default: an ordinary self-host
  imports the prebuilt index via the mirror and fetches **zero** images. Only the
  operator's index-building instance sets it),
  `OAUTH_ENABLED` (`false`; turn on the OAuth 2.1 authorization server so apps — the
  command-line client among them — can sign in through the browser and call the REST API
  with a scoped, revocable `tcgo_` token: the `/.well-known/oauth-authorization-server` +
  `/.well-known/oauth-protected-resource/api` discovery documents, dynamic client
  registration at `/api/oauth/register`, the SPA consent page's
  `/api/oauth/authorize{,/preview}` calls, the token endpoint `/api/oauth/token`, RFC 7009
  revocation at `/api/oauth/revoke`, and the `/api/auth/oauth-grants` list/revoke. Off (and
  `MCP_ENABLED` off) = none of those routes exist and a `tcgo_` bearer is a plain 401. The
  issuer is `PUBLIC_SITE_URL` and the REST API resource `PUBLIC_SITE_URL/api`, so set that
  to the real public origin first; a split deploy must also proxy the `/.well-known/oauth-*`
  and `/.well-known/openid-configuration*` root paths to the API — see `docs/invariants.md` § OAuth authorization server),
  `MCP_ENABLED` (`false`; turn on the remote MCP endpoint for hosted MCP clients (claude.ai,
  ChatGPT, Claude Code). **Implies `OAUTH_ENABLED`** (the authorization server above), and
  adds the MCP resource `PUBLIC_SITE_URL/api/mcp` as an authorization target (the default
  when a client names no `resource`) plus its
  `/.well-known/oauth-protected-resource[/api/mcp]` discovery documents, and serves the MCP
  endpoint itself at `PUBLIC_SITE_URL/api/mcp` (stateless JSON; accepts an MCP-audience OAuth
  token or a `tcgl_` API key; `Host`/`Origin` checked against `PUBLIC_SITE_URL`). How to
  connect claude.ai, ChatGPT and Claude Code: § *Connecting an assistant (MCP)* above),
  `PRINTERS_ENABLED` (`false`; turn on **thermal token printers** — a 58 mm ESP32 receipt
  printer such as the M5Stack ATOM Printer, paired to an account with a code it prints, then
  sent cards — rendered by the server — from the SPA, the REST API (API keys / OAuth apps) or,
  with `MCP_ENABLED`, the MCP `print_card` / `print_slip` tools. Adds the `/api/printers…` routes (pairing
  and device management session-only), the six printer MCP tools, and the device protocol
  under `/api/printers/device/…` (the printer's `tcgp_` token is accepted there and nowhere
  else); the pairing link the device prints is `PUBLIC_SITE_URL/printers/pair?code=…`, so set
  that to the real public origin. A print fetches the card's art crop through the image cache
  (like a card page view) and renders on the API's blocking pool. Off = none of those routes or
  tools exist and a `tcgp_` bearer is a plain 401. Wire contract:
  `docs/api-contracts.md` § *Thermal printers API contract*; rules: `docs/invariants.md`
  § Thermal printers),
  `LIFE_DEVICES_ENABLED` (`false`; turn on **life-counter devices** — a small table device with
  a knob, such as the Guition JC3636K718C knob display (round touch screen, turn-only knob)
  running the `PNRxA/tcglense-life-counter-firmware` firmware, paired to an account with a code it shows, which then lists, starts, reads
  (long poll) and changes the life totals of that account's life-counter games. Adds the
  `/api/life-devices…` routes (pairing and device management session-only, all out of the
  OpenAPI spec) and the device protocol under `/api/life-devices/device/…` (the device's
  `tcgd_` token is accepted there and nowhere else); the pairing link the device shows is
  `PUBLIC_SITE_URL/life-devices/pair?code=…`, so set that to the real public origin. With it on,
  the SPA's open live game also re-reads itself every 5 s so a device's changes appear. Off =
  none of those routes exist and a `tcgd_` bearer is a plain 401. Wire contract:
  `docs/api-contracts.md` § *Life-counter devices API contract*; rules: `docs/invariants.md`
  § Life-counter devices),
  `PRINT_ASSISTANT_ENABLED` (`false`; let **paired life counters with a microphone ask for a
  print by voice** — "two treasures", "a random human token" — ones paired before included:
  ElevenLabs writes the clip out, Claude works out what to print, and what its user confirms on the
  counter prints on their printers. The web app has no such feature; someone there can ask their
  own assistant over MCP. **It spends money** at both services on every request. Needs
  `PRINTERS_ENABLED=true`, `LIFE_DEVICES_ENABLED=true`, `ANTHROPIC_API_KEY`,
  `PRINT_ASSISTANT_MODEL` and `ELEVENLABS_API_KEY`: with any of them missing the API refuses to
  start and says which. The API must reach `api.anthropic.com` and `api.elevenlabs.io`. A request
  is sent to Anthropic and a recording to ElevenLabs (say so in your privacy policy); neither is
  logged here — so never run `RUST_LOG` at `trace` for `anthropic`, whose SDK then logs request
  bodies),
  `ANTHROPIC_API_KEY` (secret; from the Claude Console. Set a spend limit there too),
  `PRINT_ASSISTANT_MODEL` (**no default**: a current model id from
  <https://platform.claude.com/docs/en/about-claude/models/overview>; it must support tool use,
  prompt caching and the `effort` setting),
  `PRINT_ASSISTANT_USER_DAILY_LIMIT` (`30`) and `PRINT_ASSISTANT_DAILY_LIMIT` (`500`; requests per
  UTC day for one account and for the whole deployment. Counted in Redis when `REDIS_URL` is set,
  so every instance shares them, else per process and from zero after a restart. They hold with
  `RATE_LIMIT_ENABLED=false`, and when Redis can't answer the assistant refuses rather than spend
  uncounted; if Redis was unreachable at boot, that lasts until a restart),
  `ELEVENLABS_API_KEY` (secret; needs only speech-to-text access. Billed by the clip's length: the
  firmware stops at ten seconds, the server takes at most sixteen),
  `ELEVENLABS_STT_MODEL` (`scribe_v3`),
  `PRINT_ASSISTANT_VOICE_USER_DAILY_LIMIT` (`30`) and `PRINT_ASSISTANT_VOICE_DAILY_LIMIT` (`500`;
  the same caps for clips),
  `CARD_DISPLAYS_ENABLED` (`false`; turn on **card displays** — an e-paper device such as an
  Xteink X3 / X4 / X4 Pro e-reader running the `PNRxA/tcglense-card-display-firmware` firmware,
  paired to an account with a code it shows, which then shows the card its owner last sent it.
  Adds the `/api/card-displays…` routes (all session-only, all out of the OpenAPI spec) and the
  device protocol under `/api/card-displays/device/…` (the device's `tcge_` token is accepted
  there and nowhere else); the pairing link the device shows is
  `PUBLIC_SITE_URL/card-displays/pair?code=…`, so set that to the real public origin. A frame
  fetches the card's image through the image cache (like a card page view) and renders on the
  API's blocking pool, under the printers' render limit. Off = none of those routes exist and a
  `tcge_` bearer is a plain 401. Wire contract: `docs/api-contracts.md` § *Card displays API
  contract*; rules: `docs/invariants.md` § Card displays),
  `FINGERPRINT_IMPORT_ENABLED` (`true`; a self-host imports the prebuilt fingerprint index
  from the mirror at `DATASET_MIRROR_URL` (which must have `MIRROR_ENABLED=true`) so its
  scanner works with **zero** image fetches. On by default; ignored when
  `FINGERPRINT_BUILD_ENABLED` is set (the builder produces the index itself); set `false`
  to opt out of the scanner / any outbound index pull),
  `SLD_DROPS_IMPORT_ENABLED` (`true`; import the Secret Lair drop snapshot from the mirror
  at `DATASET_MIRROR_URL` daily so the app's drop titles stay current — those titles aren't
  in the bulk card API, so the mirror origin scrapes Scryfall's gallery and re-serves them.
  On by default; ignored on the mirror origin (`MIRROR_ENABLED` scrapes the source itself);
  set `false` to keep only the committed fallback snapshot / opt out of the outbound pull),
  `COMBOS_SYNC_ENABLED` (`true`; sync the Commander Spellbook combo database (issue #683) on
  the card-sync tick — a self-host pulls the mirror's compact snapshot at
  `DATASET_MIRROR_URL/api/mirror/spellbook/combos`, ETag-gated so an unchanged day is one
  `304`; the mirror origin (`SYNC_FROM_UPSTREAM=true`) fetches the upstream ~28 MB gzipped
  export itself. Set `false` to stop syncing the dataset: on a fresh instance the tables stay
  empty and the deck page's "Combos" panel / the card page's "Combos with" report that no
  combo data is present; an instance that already synced keeps serving what it holds. A
  failed or missing combo sync never fails the card-sync tick — a mirror origin that doesn't
  offer the snapshot yet is a steady state the consumer just retries),
  `COMBOS_UPSTREAM_INTERVAL_DAYS` (`30`; how often the mirror origin asks Commander Spellbook
  for the export at all — a completed import younger than this, to the nearest tick, isn't even revalidated, since
  their terms ask for sparse traffic and combos change on the order of a set release; `0` =
  every card-sync tick; a failed import retries next tick regardless; mirror consumers are
  not gated, their daily poll hits this app's own origin),
  `FINGERPRINT_ALGO_VERSION` (`1`; stamped on built fingerprints + used to load the
  match index — bump to invalidate every fingerprint and force a rebuild + client
  cache-bust when the hash algorithm changes), `FINGERPRINT_TOP_K` (`8`; how many
  ranked candidate matches a scan returns for the user to pick from, clamped `1..25`),
  `FINGERPRINT_MAX_DISTANCE` (`96`; largest Hamming distance of 256 bits still offered as
  a candidate — generous so a weak/off-angle scan still offers the right card; beyond it
  a scan resolves to no match). See `api/.env.example`.
- **Price alerts (issue #525):** `ALERTS_ENABLED` (`true`; the background evaluator
  re-prices every active alert on a tick and notifies its owner when a below/above
  threshold is crossed — Discord/Telegram, both free + user-configured, plus optional
  email; set `false` to stop all evaluation/delivery), `ALERTS_EMAIL_ENABLED` (`false`;
  the email channel is opt-in per deployment because it costs money at scale — even when
  `true`, delivery still needs `RESEND_API_KEY`, and the SPA hides the email toggle unless
  both hold), `ALERTS_INTERVAL_MINUTES` (`60`; how often the evaluator re-checks every
  active alert — hourly is plenty since catalog prices refresh at most daily). See
  `api/.env.example`.
- **Release heads-ups:** `RELEASE_ALERTS_ENABLED` (`true`; a background task that finds Secret
  Lair releases (drops, and sets that are themselves Secret Lair releases, like The Zeta Set)
  and new sets releasing the next day and delivers a day-before heads-up to users
  who opted in — per-user, in their notification settings — over the same channels as price
  alerts. Its own switch, independent of `ALERTS_ENABLED`; set `false` to stop all release
  heads-ups). Secret Lair drop dates are derived from the drop's cards' `released_at`; set dates
  come from `card_sets.released_at`. Edge-triggered (each heads-up sent once per user per
  release). See `api/.env.example`.
- **Web:** `VITE_API_URL` (default empty → relative `/api`, via the dev proxy; **required** by the
  mobile app's build, as a bare `https` origin). `VITE_PUBLIC_SITE_URL` (the mobile app's build
  only: the site's bare `https` origin, when it isn't the API's; not the same as `VITE_SITE_URL`
  below, which the app ignores). The repository **variable** `MOBILE_API_URL` is the `VITE_API_URL`
  of the `Mobile app` workflow (default `https://tcglense.com`). See
  [`mobile-app.md`](./mobile-app.md#building).
  (The Turnstile site key is no longer a web build var — it's the API's runtime
  `TURNSTILE_SITE_KEY`, fetched by the SPA from `GET /api/config`.)
  `VITE_SITE_URL` (public site origin, default `http://localhost:5173`) — used at
  **build time** for the absolute URLs in the site-root discovery files (`robots.txt`'s
  `Sitemap:` line and `llms.txt`'s spec/docs/sitemap links); in the browser, canonical
  and OG URLs are built at runtime from the API's `PUBLIC_SITE_URL` (`/api/config`'s
  `public_site_url`), or from the page's own origin until that answers and when it is unset or
  a loopback address, while the server-rendered page
  documents and the sitemap are API-served (so the API's `PUBLIC_SITE_URL` builds their
  absolute URLs and `<loc>`s). Set it in
  production CI (alongside the API's matching `PUBLIC_SITE_URL`).
