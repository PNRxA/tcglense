# Deploy: DigitalOcean App Platform (PaaS)

A managed-platform deployment of TCGLense: DigitalOcean **App Platform** runs the app
container (no server to patch), **Managed Postgres** holds the data, and **Cloudflare**
provides the CDN. This is the low-ops alternative to the Droplet stack in
[`deploy-digitalocean.md`](./deploy-digitalocean.md) — pick this one when you want
GitHub releases to deploy themselves and you don't need to run a box.

This deployment is **single-instance and Redis-free** by design.
Before accepting accounts, complete the
[production signup launch checklist](./production-signup-checklist.md). The app spec
starts with `SIGNUPS_ENABLED=false` so its first rollout stays closed.

The spec is applied by `doctl apps create/update`; the release workflow only asks an
existing app to pull the latest image and does **not** push later spec changes. For an
already-running app, confirm the live component has `SIGNUPS_ENABLED=false` and
`MAINTENANCE_MODE=false`, and change its health-check path to `/api/health` in App
Platform before this rollout (or apply the reviewed spec with `doctl apps update`,
preserving its secrets and domain). The API binds the listener as soon as the database
connection is open and runs the schema migrations in the background, so `/api/health`
answers the platform health check within its window even when a large migration takes
minutes; a startup gate presents the site as under maintenance until the migrations
finish — `/api/config` reports `maintenance_mode: true`, `/api/ready` drains with
`{"status":"maintenance"}`, and application traffic gets the maintenance `503` — so the
SPA shows its maintenance screen and nothing queries a half-migrated schema. Using
liveness for platform routing also keeps planned-maintenance responses reachable, while
`/api/ready` remains the separately monitored dependency/drain signal.

```
internet ─▶ Cloudflare (DNS · CDN · TLS · WAF)
         ─▶ DigitalOcean App Platform  (managed TLS · ingress · health checks · rollouts)
              ─▶ web  (the ONE combined-image instance: SPA + /api)
                   └─▶ DigitalOcean Managed Postgres  (private VPC, ?sslmode=require)
```

You pay for one App Platform Basic instance and for Managed Postgres, whose **disk** is the
part that grows (see [Postgres size and growth](./self-hosting.md#postgres-size-and-growth));
check DigitalOcean's current prices. Cloudflare's free plan is enough.

## Why this shape

App Platform is a PaaS, which changes three things versus the Droplet:

- **Container disk is ephemeral** (wiped on every redeploy). TCGLense caches card images
  to disk lazily, so on ephemeral disk that cache would go cold on each deploy and
  re-fetch from Scryfall. The fix is **`CDN_MODE=true`**: the origin keeps no image
  directory and streams from upstream, letting the fronting CDN hold the images — which
  is why **Cloudflare (or another caching CDN) is required**, not optional. Without a CDN
  in front, every image view re-fetches from Scryfall. Even with one, every CDN *miss*
  re-fetches upstream — add the optional [Spaces image bucket](#image-bucket-recommended)
  so the origin keeps its own durable copy instead.
- **No custom edge or source-IP firewall.** You can't reproduce the Droplet's Caddy
  `X-Forwarded-For` rewrite or the Cloudflare-IP-only firewall, so per-IP rate limiting
  is **best-effort** here — see [the rate-limit caveat](#the-rate-limit-caveat).
- **The DB is external anyway.** SQLite on ephemeral disk wouldn't survive, so this
  deployment uses Managed Postgres — the same durable store the Droplet guide recommends.

Two things stay drop-in on the published image with **no rebuild** (same as the Droplet
guide): the Turnstile **site key is applied at runtime** (`GET /api/config`), and
**`rediss://` TLS Redis is supported** if you ever add it.

Reference file: [`.do/app.yaml`](../.do/app.yaml) — the App Platform spec.

---

## 1. DigitalOcean Managed Postgres

1. **Create → Databases → PostgreSQL** (latest major). A single node with 1 vCPU and 1 GB
   RAM is enough; **choose the disk with care**, because daily price history is kept for
   good: about 30 GB to start, or 60 GB or more with `PRICE_BACKFILL_ENABLED=true`. See
   [Postgres size and growth](./self-hosting.md#postgres-size-and-growth) for
   the measurements and how to watch it. Put it in a **region you will also deploy the app
   to**, attached to a **VPC**.
2. Create a database named `tcglense` (or use `defaultdb`).
3. Your `DATABASE_URL` uses the **private** host, port `25060`, and `?sslmode=require`
   (DO requires TLS; the API supports it):
   ```
   postgres://doadmin:<password>@<private-db-host>:25060/tcglense?sslmode=require
   ```
   Keep this **direct** connection: a transaction-mode connection pool breaks the app's
   locks ([why](./self-hosting.md#use-a-direct-connection)).

After the app exists (step 3), add it to the database's **Trusted sources** so only it
can connect. You can instead **attach** the database to the app and reference
`${db.DATABASE_URL}` in the spec — either works; the standalone secret above keeps the
spec portable.

## 2. Cloudflare (required — it is the image CDN)

1. **DNS** — add an `A`/`CNAME` record for your domain pointing at the app's
   `*.ondigitalocean.app` hostname (from step 3), **proxied** (orange cloud).
2. **SSL/TLS → Overview** — set **Full (strict)** and enable **Always Use HTTPS**.
3. **Caching → Cache Rules** — add the same three rules as the Droplet guide
   ([`deploy-digitalocean.md` §4](./deploy-digitalocean.md)) so Cloudflare caches the
   catalog, **images**, sitemaps, and API docs by the origin's `Cache-Control`, and
   bypasses the per-user/live routes. The image cache is what makes `CDN_MODE=true`
   correct. (Rule 1's `/api/mirror/*` clause is a no-op here — App Platform runs with the
   dataset mirror disabled.) Rule 3 also covers the page HTML the combined image renders per
   URL (each page's own head tags; real `no-store` `404`s for unknown paths) — nothing extra to
   configure, but keep `PUBLIC_SITE_URL` set to your domain: the canonical and Open Graph URLs
   in that HTML are built from it.

> App Platform serves TLS on `*.ondigitalocean.app` directly, so this origin stays
> publicly reachable even behind Cloudflare — you can't lock ingress to Cloudflare IPs
> the way the Droplet firewall does. That's the root of the rate-limit caveat below.

## 3. Create the app

From the repo root with [`doctl`](https://docs.digitalocean.com/reference/doctl/)
authenticated (`doctl auth init`):

```sh
doctl apps create --spec .do/app.yaml
```

Before running, edit [`.do/app.yaml`](../.do/app.yaml):

- `region` — match your Managed Postgres region.
- `image.registry` — your GHCR owner (default `pnrxa`). Make the `tcglense` GHCR package
  **public** (repo → Packages → package settings) so App Platform can pull it, or add a
  `registry_credentials` block for a private pull.
- `instance_size_slug` — `basic-xs` (~1 GB) is the floor; the **first catalog sync is
  memory-hungry**, so bump a tier if the app OOMs on first boot. Confirm the slug with
  `doctl apps tier instance-size list`.
- `EMAIL_FROM` / `PUBLIC_SITE_URL` — your sending address and domain.

## 4. Set the secrets

The spec declares the secret env vars but not their values. In **App → Settings →
`web` component → Environment Variables**, set:

| Variable | Value |
|---|---|
| `JWT_SECRET` | `openssl rand -hex 32` |
| `DATABASE_URL` | the Managed Postgres **private** URL with `?sslmode=require` |
| `RESEND_API_KEY` | your [Resend](https://resend.com) key — an email provider is required before public signups (or use the Cloudflare pair below) |
| `CLOUDFLARE_EMAIL_API_TOKEN` / `CLOUDFLARE_ACCOUNT_ID` | alternative to Resend: [Cloudflare Email Service](https://developers.cloudflare.com/email-service/) — set both, or neither; configure only one provider |
| `TURNSTILE_SECRET_KEY` / `TURNSTILE_SITE_KEY` | both; required before public signups can be enabled |

Saving triggers a redeploy. The app runs migrations against Postgres on first boot, then
pulls the catalog from the TCGLense mirror in the background: cards first, then sealed
products, tags, combos and decks. How long the whole first sync takes depends on the
instance and the database; on small ones allow an hour or more, and longer for the price
backfill if you turned it on.

> **An email provider is mandatory for public signups.** The server refuses to enable
> public registration without one — either `RESEND_API_KEY` or the Cloudflare Email
> Service pair (`CLOUDFLARE_EMAIL_API_TOKEN` + `CLOUDFLARE_ACCOUNT_ID`); configure only
> one. In local development, leaving email unset returns the
> completion token in the response and skips the verified-email login gate. Use a
> verified sending domain and point `EMAIL_FROM` at it (the default
> `onboarding@resend.dev` only delivers to the Resend account owner).
>
> **Turnstile keys are all-or-nothing and required for public registration** — set
> both before changing `SIGNUPS_ENABLED` to `true`.

### Image bucket (recommended)

On ephemeral disk the origin otherwise re-downloads an image from Scryfall on every CDN
miss (Scryfall asks apps to keep their own copy). A private **Spaces** bucket fixes that:
with `IMAGE_BUCKET_*` set, the origin stores each image the first time it's viewed and
serves later misses from the bucket — one Scryfall fetch per image (and again only when
Scryfall replaces it), surviving redeploys. It overrides `CDN_MODE` as the store; **keep `CDN_MODE=true` and the Cloudflare
cache rules** — the CDN is still the first line. Any bucket failure falls back to Scryfall
(logged at warn, at most once a minute), so the bucket can't take images down.

1. **Create → Spaces Object Storage**, in the app's region (e.g. `nyc3`), **File Listing:
   Restricted** (private; no CDN needed on the Space — Cloudflare already fronts the app).
2. **Spaces Object Storage → Access Keys → Create** a key with **read/write/delete** on that
   bucket only (list access lets a missing object answer `404` instead of `403`, which would
   otherwise count as a failure).
3. In **App → Settings → `web` → Environment Variables**, add **all five in one save**
   (they're all-or-nothing — a partial set refuses to boot, so adding them one at a time
   would fail the deploy):

| Variable | Value |
|---|---|
| `IMAGE_BUCKET_ENDPOINT` | `https://<region>.digitaloceanspaces.com` — the bare region endpoint, **not** the bucket's Origin Endpoint (`https://<bucket>.<region>…`, refused at boot) |
| `IMAGE_BUCKET_NAME` | the bucket name |
| `IMAGE_BUCKET_REGION` | the region slug, e.g. `nyc3` |
| `IMAGE_BUCKET_ACCESS_KEY_ID` | the key's Access Key — **Encrypt** |
| `IMAGE_BUCKET_SECRET_ACCESS_KEY` | the key's Secret — **Encrypt** |

The same block, commented out with the production values, is in
[`.do/app.yaml`](../.do/app.yaml) for reference only — enable it from the dashboard as
above, never by applying the repo spec with `doctl apps update --spec .do/app.yaml` (that
overwrites the console-set secrets and domain; with the CLI, edit and apply the live spec
from `doctl apps spec get <APP_ID>` instead). The boot log line `image cache stores in an
object-storage bucket` confirms it's on; objects appear under `mtg/<size>/…` as images are
viewed.

## 5. Add your domain

**App → Settings → Domains** → add your domain, then create the Cloudflare DNS record
(step 2) pointing at the app's `*.ondigitalocean.app` hostname, proxied. Set
`PUBLIC_SITE_URL` to `https://<your-domain>`.

## 6. Auto-deploy on release (CI)

The release workflow ([`.github/workflows/release.yml`](../.github/workflows/release.yml))
has a `deploy-app-platform` job that, after it publishes the images for a **non-prerelease
GitHub Release**, tells App Platform to redeploy and pull the new `combined` image. It is
a **no-op until you add two repo secrets**:

| Secret | How to get it |
|---|---|
| `DIGITALOCEAN_ACCESS_TOKEN` | DO → API → Tokens (needs app read/write scope) |
| `DIGITALOCEAN_APP_ID` | `doctl apps list` (the app's UUID) |

With both set, cutting a release (`scripts/release.sh`) builds the images and then runs
`doctl apps create-deployment <APP_ID> --force-rebuild --wait`. We trigger a redeploy
(rather than pushing the whole spec) so the app's console-set secrets and domain are
**preserved** — the running app tracks the combined image's `:latest` tag, and each
release moves that tag.

**Rollback / pinning:** to pin or roll back to a specific version, export the **live** spec
(`doctl apps spec get <APP_ID> > live.yaml`), set `image.tag: vX.Y.Z` in it, and run
`doctl apps update <APP_ID> --spec live.yaml`; or roll back from the App Platform
**Activity** tab. Don't apply the repo's `.do/app.yaml`, which would overwrite the
console-set secrets and domain. While a version is pinned, a release only redeploys that
version: set the tag back to `latest` to follow releases again. An older version won't start
once a newer one has applied a database migration it doesn't know; then fix forward, or
restore the database from before the upgrade as well.

**Planned maintenance:** set the live `MAINTENANCE_MODE` environment variable to `true`.
Saving it triggers a deployment; migrations run in the background once the server is
listening, and the platform `/api/health` check keeps the instance routed so the cached SPA can read fresh
`/api/config` and application requests receive the coded maintenance `503`. Confirm
`/api/ready` reports maintenance and the log says `migrations completed`, then set the
variable back to `false` to leave the mode.

## The rate-limit caveat

The per-IP auth rate limiter keys on the client IP from the **left-most `X-Forwarded-For`
entry** when `TRUST_PROXY_HEADERS=true`. That is only spoof-proof behind a proxy that
**overwrites** XFF — which the Droplet's Caddy does (it rewrites XFF from the
un-forgeable `CF-Connecting-IP`). App Platform gives you no place to insert that rewrite,
and its `*.ondigitalocean.app` origin stays directly reachable, so a determined client
could present a spoofed left-most XFF and dodge the per-IP limit.

This is a **hardening downgrade, not a hole**:

- Rate limiting here is **abuse protection that fails open** — it is not an integrity
  control.
- The **Turnstile CAPTCHA is the real gate on auth**, and it **fails closed**.
- The spec still sets `TRUST_PROXY_HEADERS=true` on purpose: the alternative
  (`false`) would key every request on App Platform's internal router IP — one shared
  bucket that throttles *all* users together. Per-IP-but-spoofable is the better trade.

If you need spoof-proof per-IP limiting, use the Droplet stack instead
([`deploy-digitalocean.md`](./deploy-digitalocean.md)), whose Caddy + Cloudflare-only
firewall reproduce it exactly.

## Do not scale past one instance without Redis

`.do/app.yaml` sets `instance_count: 1` and no `autoscaling` block **deliberately**. The
rate limiters run **in-process** with no shared store, so a second replica keeps its own
separate buckets and the limits diverge per process. Before raising `instance_count` or
adding autoscaling, provision Redis (e.g. Upstash `rediss://…`) and set `REDIS_URL` on
the component so the limiters share state. Postgres is already shared, but two things stay
in one process's memory: **online play tables** (players on different instances would not
see the same table) and the progress of a collection import. See
[Scaling past one instance](./deploy-digitalocean.md#scaling-past-one-instance).

## 7. Verify

```sh
curl -s https://<your-domain>/api/health         # -> {"status":"ok"}
curl -s https://<your-domain>/api/ready          # -> {"status":"ready"} after a DB round-trip
curl -s https://<your-domain>/api/config          # -> {"maintenance_mode":false,"turnstile_site_key":...}
doctl apps logs <APP_ID> --type run | grep -iE "backend|migrat|listening"
```

Open the site; the catalog populates as the background sync progresses. If the site is slow
later, start with the [slow-request and slow-SQL logs](./self-hosting.md#when-the-site-is-slow).
