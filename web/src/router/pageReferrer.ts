import { ref, type Ref } from 'vue'
import {
  START_LOCATION,
  useRouter,
  type RouteLocationNormalized,
  type RouteLocationResolved,
  type Router,
} from 'vue-router'
import { stripDetailModalQuery } from '@/lib/detailModalQuery'

// The previous PAGE the user was on — the target of the full-page detail views' "back" link
// (useCardBackLink / useProductBackLink via usePageBackLink). A "page" is a path: a query- or
// hash-only navigation (opening, stepping or closing the URL-driven card/product modal, a list's
// search/sort/page change) stays on the same page and never moves the referrer, and the referrer
// itself is recorded with the detail modal's query state stripped (lib/detailModalQuery.ts), so
// following it lands on the clean page underneath rather than re-opening a modal.
//
// Auth-flow pages (route `meta.authFlow`: sign-in, sign-up, password recovery and the emailed
// one-time-token links) are a DETOUR, never a previous page. Entering one from a page P whose own
// referrer is R remembers both as the detour {page: P, referrer: R}; leaving the flow for a page T
// resolves it: T is P again (signed in from P's own "Sign in" button and sent back) → R, else → P
// (bounced off a sign-in-only link on P, or sent on to another page). With no P (a direct load of
// /login, an emailed link) it resolves to null — the views' static fallback.
//
// Tracked once per router in a single `afterEach`, and stamped onto the current history entry's
// state — the referrer under PAGE_REFERRER_STATE_KEY, an auth page's detour under
// PAGE_DETOUR_STATE_KEY — so it survives a reload and Back/Forward: returning to an entry restores
// ITS referrer, not whatever page was visited after it. Per successful navigation (an aborted or
// cancelled one changes nothing), the destination entry is:
//
// 1. an auth-flow page → its detour is, in order: the one already stamped on the entry (a
//    Back/Forward pop, a reload, the token scrub's same-path `replace`); on a first navigation
//    (a direct load) {page: vue-router's `state.back` when it is a different, non-auth page,
//    referrer: null}; coming from another auth page, the current detour carried forward
//    (login → register → forgot-password); otherwise {page: the page we came from minus any open
//    modal, referrer: its referrer}. Its referrer is the detour's page;
// 2. a normal page whose entry carries a detour stamp → the auth entry it replaced (a
//    `router.replace` out of the flow keeps the replaced entry's state): resolve that detour;
// 3. a normal page whose entry carries a referrer stamp — a Back/Forward pop, a reload, or a
//    `router.replace` (vue-router's replace keeps the replaced entry's state, and a replaced page
//    is gone from the history stack, so its referrer is the right one to inherit) → use it;
// 4. the first navigation with no stamp (a fresh tab, a deep link, or an entry from before this
//    tracker existed) → vue-router's own `state.back`, but only when it is a different, non-auth
//    page;
// 5. same path as the page we were on → in-page navigation, carry the current value forward;
// 6. coming from an auth-flow page → resolve the current detour;
// 7. otherwise → the page we came from, minus any open modal.
//
// Last, a referrer that resolves to the current path is never a previous page (e.g. A → B
// replaced by A again), so it reads as null — the views' static fallback. Every normal page is
// stamped with a null detour, so a detour never outlives the auth entry it belongs to.
//
// The stamp goes through vue-router's own `history.replace`, not a raw `replaceState`, so the
// router's internal state copy stays in sync. Under web history that merges into the entry's
// existing state (back/forward/position kept); `scroll` is passed through explicitly because
// `replace` would otherwise reset it to null and lose a saved position a later reload would
// restore. A push always starts its new entry from a fresh state, so a stamp never leaks onto a
// different entry. Under memory history (unit tests) a replace starts the entry's state afresh,
// so a same-path replace loses the stamp and rules 1/5 carry the in-memory value instead.

/** The history-state key the referrer is stamped under. */
export const PAGE_REFERRER_STATE_KEY = 'tcglPageReferrer'

/** The history-state key an auth-flow entry's detour is stamped under. */
export const PAGE_DETOUR_STATE_KEY = 'tcglPageDetour'

/** The page an auth-flow detour started from, and that page's own referrer. */
interface Detour {
  page: string | null
  referrer: string | null
}

interface Tracker {
  referrer: Ref<string | null>
  detour: Detour | null
}

const trackers = new WeakMap<Router, Tracker>()

/** `location`'s full path with the detail modal's query state removed. */
function pagePath(router: Router, location: RouteLocationNormalized | RouteLocationResolved) {
  return router.resolve({
    path: location.path,
    query: stripDetailModalQuery(location.query, location.params),
    hash: location.hash,
  }).fullPath
}

/** The current entry's stamp: a string or null when stamped, undefined when never stamped. */
function readStamp(router: Router): string | null | undefined {
  const state = router.options.history.state as Record<string, unknown> | null | undefined
  if (!state || !(PAGE_REFERRER_STATE_KEY in state)) return undefined
  const value = state[PAGE_REFERRER_STATE_KEY]
  return typeof value === 'string' ? value : null
}

function nullableString(value: unknown): string | null {
  return typeof value === 'string' ? value : null
}

/** The current entry's detour stamp, or null when it has none. */
function readDetour(router: Router): Detour | null {
  const state = router.options.history.state as Record<string, unknown> | null | undefined
  const value = state?.[PAGE_DETOUR_STATE_KEY]
  if (!value || typeof value !== 'object') return null
  const { page, referrer } = value as Record<string, unknown>
  return { page: nullableString(page), referrer: nullableString(referrer) }
}

/** vue-router's own record of the previous entry, when it is a different, non-auth page than
 * `path`. */
function fromBackState(router: Router, path: string): string | null {
  const back = router.options.history.state?.back
  if (typeof back !== 'string') return null
  const resolved = router.resolve(back)
  if (resolved.path === path || resolved.meta.authFlow) return null
  return pagePath(router, resolved)
}

/** Where "back" points on leaving the auth flow for `to`: past the detour to the page it started
 * from — or, when `to` IS that page (sent back after signing in from it), to that page's own
 * referrer. */
function resolveDetour(router: Router, detour: Detour | null, to: RouteLocationNormalized) {
  if (!detour || detour.page === null) return null
  return router.resolve(detour.page).path === to.path ? detour.referrer : detour.page
}

function sameDetour(a: Detour | null, b: Detour | null) {
  return a === b || (!!a && !!b && a.page === b.page && a.referrer === b.referrer)
}

function writeStamp(router: Router, value: string | null, detour: Detour | null) {
  if (readStamp(router) === value && sameDetour(readDetour(router), detour)) return
  const history = router.options.history
  history.replace(history.location, {
    scroll: history.state?.scroll ?? null,
    [PAGE_REFERRER_STATE_KEY]: value,
    // A plain object: history state must be structured-cloneable.
    [PAGE_DETOUR_STATE_KEY]: detour && { page: detour.page, referrer: detour.referrer },
  })
}

/**
 * Start tracking the previous page for `router` (idempotent) and return its reactive value: the
 * previous page's full path with modal state stripped, or null when there is none. Installed at
 * router creation (router/index.ts) so it sees every navigation; a router that never installed
 * it is seeded from the current entry on first use.
 */
export function trackPageReferrer(router: Router): Readonly<Ref<string | null>> {
  const existing = trackers.get(router)
  if (existing) return existing.referrer

  const tracker: Tracker = { referrer: ref<string | null>(null), detour: null }
  trackers.set(router, tracker)
  const { referrer } = tracker

  const current = router.currentRoute.value
  if (current !== START_LOCATION) {
    const stamp = readStamp(router)
    referrer.value = stamp !== undefined ? stamp : fromBackState(router, current.path)
    if (current.meta.authFlow) tracker.detour = readDetour(router)
  }

  router.afterEach((to, from, failure) => {
    if (failure) return
    const stamp = readStamp(router)
    const stampedDetour = readDetour(router)
    let value: string | null
    let detour: Detour | null = null
    if (to.meta.authFlow) {
      detour =
        stampedDetour ??
        (from === START_LOCATION
          ? { page: fromBackState(router, to.path), referrer: null }
          : from.meta.authFlow
            ? (tracker.detour ?? { page: null, referrer: null })
            : { page: pagePath(router, from), referrer: referrer.value })
      value = detour.page
    } else if (stampedDetour) value = resolveDetour(router, stampedDetour, to)
    else if (stamp !== undefined) value = stamp
    else if (from === START_LOCATION) value = fromBackState(router, to.path)
    else if (to.path === from.path) value = referrer.value
    else if (from.meta.authFlow) value = resolveDetour(router, tracker.detour, to)
    else value = pagePath(router, from)
    if (value !== null && router.resolve(value).path === to.path) value = null
    referrer.value = value
    tracker.detour = detour
    writeStamp(router, value, detour)
  })

  return referrer
}

/** The previous page for the app's router — see trackPageReferrer. */
export function usePageReferrer(): Readonly<Ref<string | null>> {
  return trackPageReferrer(useRouter())
}
