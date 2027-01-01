import type { Router } from 'vue-router'
import { siteOrigin } from '@/lib/siteUrl'
import { openInBrowser } from './browser'

// Where a link goes inside the app. The webview shows only the app itself; every other page opens
// in the system browser, and a link to our own site stays in the app when the app has that page.

/** Pages that only make sense on the site: they need Turnstile, the site's cookie, or a browser
 * (`/docs` calls the API from the page). Opened there instead. */
const BROWSER_ONLY_PATHS = [
  '/docs',
  '/cli-login',
  '/oauth/authorize',
  '/forgot-password',
  '/reset-password',
  '/complete-registration',
  '/verify-email',
]

export function isBrowserOnlyPath(path: string): boolean {
  const clean = path.replace(/\/+$/, '').toLowerCase()
  return clean.startsWith('/api/') || BROWSER_ONLY_PATHS.includes(clean)
}

export type LinkAction =
  /** Leave it to the page (the router, an in-page anchor) or the OS (`mailto:`). */
  { kind: 'default' } | { kind: 'route'; path: string } | { kind: 'browser'; url: string }

/** `URL.origin` is the string "null" for `capacitor://localhost`, so compare the parts. */
function base(url: URL): string {
  return `${url.protocol}//${url.host}`
}

export function classifyLink(
  href: string,
  context: { newTab: boolean; appUrl: string; siteOrigin: string },
): LinkAction {
  let url: URL
  const app = new URL(context.appUrl)
  try {
    url = new URL(href, app)
  } catch {
    return { kind: 'default' }
  }
  const inApp = base(url) === base(app)
  if (!inApp && url.protocol !== 'https:' && url.protocol !== 'http:') return { kind: 'default' }
  if (!inApp && base(url) !== context.siteOrigin) return { kind: 'browser', url: url.href }

  const path = url.pathname + url.search + url.hash
  if (isBrowserOnlyPath(url.pathname)) {
    return { kind: 'browser', url: context.siteOrigin + path }
  }
  return inApp && !context.newTab ? { kind: 'default' } : { kind: 'route', path }
}

function follow(href: string, newTab: boolean, router: Router): boolean {
  const action = classifyLink(href, {
    newTab,
    appUrl: window.location.href,
    siteOrigin: siteOrigin(),
  })
  if (action.kind === 'route') void router.push(action.path)
  if (action.kind === 'browser') void openInBrowser(action.url)
  return action.kind !== 'default'
}

/** One delegated handler for every link, plus `window.open`. A click a component handled itself
 * (`RouterLink`) arrives already prevented. */
export function installLinkHandling(router: Router): void {
  document.addEventListener('click', (event) => {
    if (event.defaultPrevented || !(event.target instanceof Element)) return
    const link = event.target.closest<HTMLAnchorElement>('a[href]')
    if (!link || link.hasAttribute('download')) return
    if (follow(link.href, link.target === '_blank', router)) event.preventDefault()
  })
  window.open = (url) => {
    if (url) follow(String(url), true, router)
    return null
  }
}
