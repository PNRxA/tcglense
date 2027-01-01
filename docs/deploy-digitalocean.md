# Deploy: DigitalOcean + Upstash + Cloudflare

A recommended production deployment of TCGLense on managed services, for a single
API instance at low/moderate traffic. One DigitalOcean Droplet runs the app; the
database, cache, and CDN are managed.

Before accepting accounts, complete the
[production signup launch checklist](./production-signup-checklist.md). This stack
defaults `SIGNUPS_ENABLED` to `false` so the first deploy can be verified safely.

- **Compute** — a DigitalOcean Droplet running the **combined** Docker image (the API
  serves both `/api` and the SPA, so everything is same-origin and the httpOnly
  refresh cookie stays first-party).
- **Database** — DigitalOcean **Managed Postgres** (daily backups + point-in-time
  recovery, on the droplet's private VPC network).
- **Cache / rate-limit store** — **Upstash Redis** (`rediss://`, TLS).
- **CDN / web / DNS / TLS** — **Cloudflare** (free plan: global CDN, TLS, WAF).

You pay for the Droplet and for Managed Postgres, whose **disk** is the part that grows (see
[Postgres size and growth](./self-hosting.md#postgres-size-and-growth)); check
DigitalOcean's current prices. Upstash's and Cloudflare's free plans are usually enough.

```
internet ─▶ Cloudflare (DNS · CDN · TLS · WAF)
         ─▶ [DO cloud firewall: inbound 443/80 from Cloudflare IPs only]
         ─▶ Droplet: Caddy (origin TLS · rewrites XFF ⟵ CF-Connecting-IP)
                  ─▶ api (combined image: SPA + /api)
                       ├─▶ DigitalOcean Managed Postgres  (private VPC, ?sslmode=require)
                       └─▶ Upstash Redis                  (rediss://…, TLS)
```

Two things make this stack drop-in on the published image, with **no rebuild**:

- The **Turnstile site key is set at runtime** (`TURNSTILE_SITE_KEY` on the API,
  served to the SPA via `GET /api/config`) — you don't bake a CAPTCHA key into a
  custom web build.
- **`rediss://` (TLS) Redis is supported**, so a hosted provider like Upstash works
  directly (no private-network Redis required).

Reference files live in [`deploy/`](../deploy):
[`docker-compose.do.yml`](../deploy/docker-compose.do.yml),
[`do.Caddyfile`](../deploy/do.Caddyfile), and
[`do.env.example`](../deploy/do.env.example).

---

## 1. DigitalOcean Managed Postgres

1. **Create → Databases → PostgreSQL** (latest major). A single node with 1 vCPU and 1 GB
   RAM is enough; **choose the disk with care**, because daily price history is kept for
   good: about 30 GB to start, or 60 GB or more with `PRICE_BACKFILL_ENABLED=true`. See
   [Postgres size and growth](./self-hosting.md#postgres-size-and-growth) for
   the measurements and how to watch it. Place it in the region you'll run the droplet in
   and attach it to a **VPC**.
2. In **Connection details**, switch to **VPC network** and copy the *private* host.
   Create a database named `tcglense` (or use the default `defaultdb`).
3. After the droplet exists (step 3), add it to the database's **Trusted sources** so
   only it can connect.
4. Your `DATABASE_URL` uses the **private** host, port `25060`, and `?sslmode=require`
   (DO requires TLS; the API supports it):
   ```
   postgres://doadmin:<password>@<private-db-host>:25060/tcglense?sslmode=require
   ```
   Keep this **direct** connection: a transaction-mode connection pool breaks the app's
   locks ([why](./self-hosting.md#use-a-direct-connection)).

Managed Postgres gives you **automatic daily backups + PITR** — that's the durability
you're paying for, and why the droplet itself stays stateless.

## 2. Upstash Redis

Redis backs the cross-instance rate limiters. At a **single** API instance it's
optional (the limiter runs in-memory and fails open); add it when you want shared
state or plan to scale to more than one replica.

1. Create a Redis database at [upstash.com](https://upstash.com) in (or near) your
   droplet's region.
2. Copy the **`rediss://…` connection string** (the TLS endpoint) into `REDIS_URL`.
   The API speaks the Redis protocol over TLS directly — Upstash's REST API is not
   used. A rate limiter's command volume is tiny, so the free tier is usually enough.

> The URL must be `rediss://` (TLS). A plain `redis://` to Upstash won't connect.

## 3. DigitalOcean Droplet

1. **Create → Droplet** in the **same region + VPC** as the database. Ubuntu LTS,
   **2 GB** of RAM is comfortable during the first catalog sync (1 GB works but is tight
   while the initial import runs).
2. Install Docker + the compose plugin.
3. Put the deploy files on the box by cloning the repo — the commands below are run
   from the repo root, where the `deploy/` directory lives. (If you'd rather copy just
   the `deploy/` files somewhere flat, drop the `deploy/` prefix from the commands in
   step 6 and run them from that directory.)

## 4. Cloudflare

1. **DNS** — add an `A` record for your apex (and `www`) pointing at the droplet's
   public IP, **proxied** (orange cloud).
2. **SSL/TLS → Overview** — set the mode to **Full (strict)** and enable **Always Use
   HTTPS**.
3. **SSL/TLS → Origin Server → Create Certificate** — save the certificate and key as
   `origin/cert.pem` and `origin/key.pem` next to the compose file (Caddy serves them
   as the origin cert).
4. **Caching → Cache Rules** (free plan) — add these three so Cloudflare honors the
   `Cache-Control` the API already emits (the origin sends the right header per route;
   these just tell Cloudflare which paths are cacheable):

   **Rule 1 — cache the catalog, images, sitemaps, API docs, and the dataset mirror.** *Eligibility* →
   Eligible for cache; *Edge TTL* → "Use cache-control header if present, bypass if
   not"; *Browser TTL* → Respect origin. Expression (the `/api/sitemap*` lines cover
   the legacy aliases; the canonical root `/sitemap.xml` + `/sitemaps/*` paths — issue
   #294 — fall under Rule 3, which already respects the origin's sitemap
   `Cache-Control`; the `/api/openapi.json` line covers the public OpenAPI document —
   issue #284; the interactive reference is the SPA's `/docs` route, static web assets
   that need no API rule; the `/api/mirror/*` line — issue #192 — makes Cloudflare honor
   the dataset mirror's per-route `Cache-Control` and matters only on a mirror host
   (`MIRROR_ENABLED=true`, like the public site), a harmless no-op otherwise — keep it
   under this *honor-origin* rule, **never a fixed Edge TTL**, or the mirror's
   deliberately shorter bulk-file TTL collapses into the catalog's):
   ```
   (starts_with(http.request.uri.path, "/api/games") and not ends_with(http.request.uri.path, "/status"))
   or starts_with(http.request.uri.path, "/api/u/")
   or http.request.uri.path eq "/api/sitemap.xml"
   or starts_with(http.request.uri.path, "/api/sitemaps/")
   or http.request.uri.path eq "/api/openapi.json"
   or starts_with(http.request.uri.path, "/api/mirror/")
   ```

   The `/api/u/` line (issue #413) makes Cloudflare honor the public
   shared-collection/deck reads' `s-maxage=300` — successes cache for up to 5
   minutes, errors are `no-store` (never pinned), and un-sharing propagates within
   the same ≤ 5-minute bound. Without it these routes emit the header but are
   never edge-cached (Cloudflare skips `/api/*` by default), so every public share
   view reaches the origin.

   **Rule 2 — bypass everything per-user or live.** *Eligibility* → Bypass cache.
   Expression:
   ```
   starts_with(http.request.uri.path, "/api/auth/")
   or starts_with(http.request.uri.path, "/api/collection/")
   or starts_with(http.request.uri.path, "/api/wishlist/")
   or (starts_with(http.request.uri.path, "/api/games") and ends_with(http.request.uri.path, "/status"))
   ```

   **Rule 3 — cache the SPA HTML pages and assets.** *Eligibility* → Eligible for
   cache; *Edge TTL* → "Use cache-control header if present, bypass if not"; *Browser
   TTL* → Respect origin. Expression:
   ```
   not starts_with(http.request.uri.path, "/api/")
   ```

   The combined image renders each page's HTML itself (its own title, description,
   canonical, Open Graph tags and JSON-LD, and a real `404` + `noindex` for unknown paths)
   — nothing to configure beyond `PUBLIC_SITE_URL`, which every absolute URL in it is built
   from. That HTML depends on the URL alone (never cookies or `Host`), so Rule 3's per-URL
   caching is correct: pages are `public, no-cache` + `ETag` (revalidated each use), and
   the `404`s are `no-store`, never pinned.

   `GET /api/config` is `no-store` at the origin, so Cloudflare never caches it — the
   SPA always reads a fresh Turnstile site key.

   **OAuth / remote MCP (`OAUTH_ENABLED=true` / `MCP_ENABLED=true`).** To turn either on, set
   it in your `.env` and recreate the api container (`docker compose -f
   deploy/docker-compose.do.yml --env-file .env up -d`) — `docker-compose.do.yml` passes both
   through to the container (default `false`); a variable the compose file doesn't list would
   never reach it. Check with `curl https://<your-domain>/api/config`: `mcp_enabled` (and
   `mcp_url`) show MCP is live. The combined image and `do.Caddyfile` already send
   the root `/.well-known/oauth-*` discovery documents to the API (and answer every unserved
   discovery probe, `openid-configuration` included, with a 404 rather than the SPA), so no
   routing change is needed. Cache-wise: `/api/oauth/*` and `/api/mcp` match **no** rule (Cloudflare never
   caches `/api/*` without one, and both are `no-store` at the origin) — so no new bypass
   entry is required (adding both prefixes to Rule 2 is optional, to document intent);
   `/api/auth/oauth-grants` is already under Rule 2; `/.well-known/oauth-*` falls under
   Rule 3 and caches for the origin's hour, which is correct for these public documents.
   **Do not let Cloudflare challenge** `/api/mcp`, `/api/oauth/*` or `/.well-known/oauth-*`:
   the assistant platforms call them server-to-server with no browser, so a managed/JS
   challenge, *Under Attack* mode or Bot Fight Mode breaks the connection — turn Bot Fight
   Mode off on Free (it can't be scoped), or use a WAF **Skip** rule for those paths on
   Pro+. See the [self-hosting guide](./self-hosting.md#oauth-and-remote-mcp-oauth_enabled--mcp_enabled).

## 5. DigitalOcean cloud firewall

The origin trusts `CF-Connecting-IP` for rate-limiting (see the Caddyfile), so the
origin must only be reachable *through* Cloudflare — otherwise a client could hit it
directly and forge that header.

Create a firewall on the droplet:

- **Inbound** TCP `443` and `80` from **Cloudflare's IP ranges only**
  (<https://www.cloudflare.com/ips>), plus TCP `22` from your admin IP. Deny the rest.

> Prefer no open ports at all? Run a **Cloudflare Tunnel** (`cloudflared`) sidecar
> instead of opening 443 — ingress is then Cloudflare-only by construction, and you
> can drop the Origin cert. You still keep Caddy for the `X-Forwarded-For` rewrite.

## 6. Configure and launch

From the repo root on the droplet:

```sh
cp deploy/do.env.example .env          # then fill it in (see below)
mkdir -p deploy/origin                 # place cert.pem + key.pem here (step 4.3)
docker compose -f deploy/docker-compose.do.yml --env-file .env up -d
docker compose -f deploy/docker-compose.do.yml logs -f api
```

Fill in `.env` (full annotated template in
[`deploy/do.env.example`](../deploy/do.env.example)):

| Variable | Value |
|---|---|
| `SITE_ADDRESS` | your domain, e.g. `tcglense.example.com` |
| `JWT_SECRET` | `openssl rand -hex 32` |
| `DATABASE_URL` | the DO Managed Postgres **private** URL with `?sslmode=require` |
| `REDIS_URL` | the Upstash `rediss://…` URL (or leave empty for the in-memory limiter) |
| `TURNSTILE_SECRET_KEY` / `TURNSTILE_SITE_KEY` | both; required by this public stack |
| `RESEND_API_KEY` / `EMAIL_FROM` | an email provider is required in production (Resend, or Cloudflare Email Service — see below) |
| `SIGNUPS_ENABLED` | leave `false` until the production signup checklist passes |
| `MAINTENANCE_MODE` | leave `false`; set `true` and recreate the API container for a planned upgrade |

## 7. Two things not to miss

- **Email is mandatory before public signups open.** This reference Compose stack
  uses `RESEND_API_KEY` and a verified-domain `EMAIL_FROM` at startup; the API
  refuses to enable internet-facing signups without an email provider. In local development, leaving
  email unset makes registration return
  the completion token in the response and login skips the verified-email gate — so
  that bypass must never be exposed publicly. Set up [Resend](https://resend.com) with a
  verified sending domain and point `EMAIL_FROM` at it (the default
  `onboarding@resend.dev` only delivers to the Resend account owner). Alternatively, use
  [Cloudflare Email Service](https://developers.cloudflare.com/email-service/) by setting
  `CLOUDFLARE_EMAIL_API_TOKEN` + `CLOUDFLARE_ACCOUNT_ID` instead of `RESEND_API_KEY`
  (configure only one provider).
- **Turnstile is required by this production stack.** Set **both**
  `TURNSTILE_SECRET_KEY` and `TURNSTILE_SITE_KEY`; a missing or mismatched pair makes
  Compose/the API refuse to boot. Both live on the API now; the public site key is served to the SPA at runtime
  (`GET /api/config`), so you never rebuild the image to change it.

## 8. Verify

```sh
curl -s https://<your-domain>/api/health         # -> {"status":"ok"}
curl -s https://<your-domain>/api/ready          # -> {"status":"ready"} after a DB round-trip
curl -s https://<your-domain>/api/config          # -> {"maintenance_mode":false,"turnstile_site_key":...}
docker compose -f deploy/docker-compose.do.yml logs api | grep -iE "backend|migrat|redis"
```

On first boot the API runs migrations against Postgres, then pulls the card catalog
from the TCGLense mirror in the background. Open the site; cards appear first, and sealed
products, tags, combos and decks follow as the sync goes on. How long the whole first sync
takes depends on the droplet and the database; on a small one allow an hour or more, and
longer for the price backfill if you turned it on.

If the site is slow later, start with the
[slow-request and slow-SQL logs](./self-hosting.md#when-the-site-is-slow).

## Scaling past one instance

This stack is single-instance by design. To run **multiple API replicas** (behind a
DO Load Balancer):

- Postgres is already shared — good.
- **Set `REDIS_URL`** (Upstash) on every replica so the per-IP rate limiters (and
  the analytics response cache) share state instead of diverging per process.
- Keep `CDN_MODE=true` so replicas don't rely on a local image cache.
- **Migrations and the daily card sync coordinate themselves** via Postgres
  advisory locks (issue #413): simultaneous boots serialise `Migrator::up`, and
  exactly one replica runs each sync tick — a peer ticking while the leader is
  mid-import skips its turn instead of starting a second full ~500 MB import.
  A crashed leader's session lock auto-releases, so the next tick self-heals.
  Optionally set `SYNC_ON_STARTUP=false` on all-but-one replica anyway to skip
  even the (cheap, version-gated) tick probes on the others — just never on
  *every* replica, or nothing syncs.
- **Online play tables live in one process's memory**, so a table whose players reach
  different replicas splits. Route `/api/tools/*/play/*` and `/api/mcp` to a single replica.
- The collection **import-job registry stays per-process** (a poll can 404 when a
  non-sticky LB routes it to the other replica — a documented, accepted tradeoff;
  see `docs/tradeoffs.md` §Collection import).

Everything else is unchanged.
