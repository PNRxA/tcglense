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
// Tracked once per router in a single `afterEach`, and stamped onto the current history entry's
// state under PAGE_REFERRER_STATE_KEY so it survives a reload and Back/Forward: returning to an
// entry restores ITS referrer, not whatever page was visited after it. Per successful navigation:
//
// 1. the destination entry already carries a stamp — a Back/Forward pop, a reload, or a
//    `router.replace` (vue-router's replace keeps the replaced entry's state, and a replaced page
//    is gone from the history stack, so its referrer is the right one to inherit) → use it;
// 2. same path as the page we were on → in-page navigation, carry the current value forward;
// 3. the first navigation with no stamp (a fresh tab, a deep link, or an entry from before this
//    tracker existed) → vue-router's own `state.back`, but only when it is a different page;
// 4. leaving a guest-only page (login/register — the auth guard's detour) → carry its referrer
//    forward, so signing in doesn't make "back" point at the sign-in form;
// 5. otherwise → the page we came from, minus any open modal.
//
// A referrer that resolves to the current path is never a previous page (e.g. A → B replaced by
// A again), so it reads as null — the views' static fallback.
//
// The stamp goes through vue-router's own `history.replace`, not a raw `replaceState`, so the
// router's internal state copy stays in sync. Under web history that merges into the entry's
// existing state (back/forward/position kept); `scroll` is passed through explicitly because
// `replace` would otherwise reset it to null and lose a saved position a later reload would
// restore. A push always starts its new entry from a fresh state, so a stamp never leaks onto a
// different entry. Under memory history (unit tests) the state is per-entry too, so the same
// logic holds.

/** The history-state key the referrer is stamped under. */
export const PAGE_REFERRER_STATE_KEY = 'tcglPageReferrer'

const trackers = new WeakMap<Router, Ref<string | null>>()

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

/** vue-router's own record of the previous entry, when it is a different page than `path`. */
function fromBackState(router: Router, path: string): string | null {
  const back = router.options.history.state?.back
  if (typeof back !== 'string') return null
  const resolved = router.resolve(back)
  return resolved.path === path ? null : pagePath(router, resolved)
}

function writeStamp(router: Router, value: string | null) {
  if (readStamp(router) === value) return
  const history = router.options.history
  history.replace(history.location, {
    scroll: history.state?.scroll ?? null,
    [PAGE_REFERRER_STATE_KEY]: value,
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
  if (existing) return existing

  const referrer = ref<string | null>(null)
  trackers.set(router, referrer)

  const current = router.currentRoute.value
  if (current !== START_LOCATION) {
    const stamp = readStamp(router)
    referrer.value = stamp !== undefined ? stamp : fromBackState(router, current.path)
  }

  router.afterEach((to, from, failure) => {
    if (failure) return
    const stamp = readStamp(router)
    let value: string | null
    if (stamp !== undefined) value = stamp
    else if (from === START_LOCATION) value = fromBackState(router, to.path)
    else if (to.path === from.path || from.meta.requiresGuest) value = referrer.value
    else value = pagePath(router, from)
    if (value !== null && router.resolve(value).path === to.path) value = null
    referrer.value = value
    writeStamp(router, value)
  })

  return referrer
}

/** The previous page for the app's router — see trackPageReferrer. */
export function usePageReferrer(): Readonly<Ref<string | null>> {
  return trackPageReferrer(useRouter())
}
