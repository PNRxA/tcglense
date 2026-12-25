// The one place the SPA turns a path into a link somebody else can open: share links, invite
// links, canonical URLs, JSON-LD ids.
//
// The origin is the site's public one (`public_site_url` in GET /api/config, i.e. the API's
// PUBLIC_SITE_URL — what the server-rendered head and every emailed link already use), not
// `window.location.origin`: inside a packaged app the page's own origin is
// `capacitor://localhost`, which opens nowhere else. Until the config answers, and on a
// deployment that hasn't set a public URL (the API then sends `null`), it is the origin the page
// was loaded from — or, in the packaged app, the site the app was built for.
//
// Not for reaching the API or the room socket — those follow `API_URL` / the page's own origin.

import { shallowRef } from 'vue'

// Reactive, so a link rendered before the config lands corrects itself when it does.
const publicSiteUrl = shallowRef<string | null>(null)

let fallbackOrigin: string | null = null

/** What to use while no public origin is configured, instead of the page's own. Set once, by the
 * packaged app at boot. */
export function setFallbackSiteOrigin(origin: string | null): void {
  fallbackOrigin = origin?.replace(/\/+$/, '') || null
}

/** Record the configured public origin. Called by `getConfig` on every config read; an older
 * API's missing field counts as "not configured". */
export function setPublicSiteUrl(url: string | null | undefined): void {
  publicSiteUrl.value = url?.replace(/\/+$/, '') || null
}

/** The origin links to this site should carry, without a trailing slash. */
export function siteOrigin(): string {
  if (publicSiteUrl.value) return publicSiteUrl.value
  if (fallbackOrigin) return fallbackOrigin
  return typeof window === 'undefined' ? '' : window.location.origin
}

/** Resolve a path or absolute URL to an absolute URL; `undefined` passes through. */
export function absoluteUrl(pathOrUrl: string | null | undefined): string | undefined {
  if (!pathOrUrl) return undefined
  if (/^https?:\/\//i.test(pathOrUrl)) return pathOrUrl
  return `${siteOrigin()}${pathOrUrl.startsWith('/') ? pathOrUrl : `/${pathOrUrl}`}`
}
