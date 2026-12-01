import { afterEach, describe, expect, it } from 'vitest'
import {
  createMemoryHistory,
  createRouter,
  createWebHistory,
  START_LOCATION,
  type Router,
} from 'vue-router'
import {
  PAGE_DETOUR_STATE_KEY,
  PAGE_REFERRER_STATE_KEY,
  trackPageReferrer,
} from '@/router/pageReferrer'

const view = { template: '<div />' }
const routes = [
  { path: '/', name: 'home', component: view },
  { path: '/cards/:game/cards', name: 'game-cards', component: view },
  { path: '/cards/:game/sets/:code', name: 'set', component: view },
  { path: '/cards/:game/cards/:id', name: 'card', component: view },
  { path: '/sealed/:game/:id', name: 'sealed-product', component: view },
  // A `:game`-less route: the modal carries its game in `?game=` here.
  { path: '/u/:handle/decks/:id', name: 'public-deck', component: view },
  { path: '/profile', name: 'profile', component: view, meta: { requiresAuth: true } },
  // The auth flow, as router/index.ts flags it. The token routes are not guest-only.
  { path: '/login', name: 'login', component: view, meta: { requiresGuest: true, authFlow: true } },
  {
    path: '/register',
    name: 'register',
    component: view,
    meta: { requiresGuest: true, authFlow: true },
  },
  { path: '/forgot-password', name: 'forgot-password', component: view, meta: { authFlow: true } },
  {
    path: '/complete-registration',
    name: 'complete-registration',
    component: view,
    meta: { authFlow: true },
  },
  { path: '/blocked', name: 'blocked', component: view, beforeEnter: () => false },
  { path: '/old-set', redirect: '/cards/mtg/sets/blb' },
]

const routers: Router[] = []
afterEach(() => {
  // Detach each router's popstate listener so a later test's history traversal can't drive (and
  // re-stamp through) a router from an earlier one.
  for (const router of routers.splice(0)) router.options.history.destroy()
})

// A web-history router over jsdom's (shared, persistent) window.history. `fresh` wipes the
// current entry's state first, so the first navigation is a genuine direct load with no
// referrer; without it the router starts from whatever entry is current — a reload.
function makeRouter({ fresh }: { fresh: boolean }) {
  if (fresh) window.history.replaceState(null, '', '/')
  const router = createRouter({ history: createWebHistory(), routes })
  routers.push(router)
  const referrer = trackPageReferrer(router)
  return { router, referrer }
}

// Start a fresh "tab" at `first` (a direct load), then push each of `then` in turn.
async function visit(first: string, ...then: string[]) {
  const made = makeRouter({ fresh: true })
  await made.router.push(first)
  for (const path of then) await made.router.push(path)
  return made
}

// Reload the current entry: a brand-new router reading the entry's surviving history state.
async function reload() {
  const made = makeRouter({ fresh: false })
  await made.router.push(window.location.pathname + window.location.search)
  return made
}

// Browser Back/Forward: wait for the router to finish the popstate-driven navigation.
function traverse(router: Router, delta: number) {
  return new Promise<void>((resolve) => {
    const stop = router.afterEach(() => {
      stop()
      resolve()
    })
    window.history.go(delta)
  })
}
const back = (router: Router) => traverse(router, -1)
const forward = (router: Router) => traverse(router, 1)

describe('trackPageReferrer', () => {
  it('is null on a direct load', async () => {
    const { referrer } = await visit('/cards/mtg/cards/c1')
    expect(referrer.value).toBeNull()
  })

  it('records the page navigated from', async () => {
    const { referrer } = await visit('/cards/mtg/sets/blb', '/cards/mtg/cards/c1')
    expect(referrer.value).toBe('/cards/mtg/sets/blb')
  })

  // The reported bug: open a modal on the page, close it — the back target must still be the
  // previous page, not the page-with-the-modal (which the old per-view capture recorded).
  it('ignores opening and closing a modal on the current page', async () => {
    const { router, referrer } = await visit('/cards/mtg/sets/blb', '/sealed/mtg/900003')
    await router.push({ query: { card: 'c1' } })
    expect(referrer.value).toBe('/cards/mtg/sets/blb')
    await router.push({ query: {} })
    expect(referrer.value).toBe('/cards/mtg/sets/blb')
  })

  it('ignores stepping through the modal (replace) and in-page list state changes', async () => {
    const { router, referrer } = await visit('/cards/mtg/sets/blb', '/sealed/mtg/900003')
    await router.push({ query: { card: 'c1' } })
    await router.replace({ query: { card: 'c2' } })
    await router.push({ query: {} })
    await router.push({ query: { q: 'bolt', sort: 'name:asc' } })
    await router.replace({ query: { q: 'bolt', sort: 'price:desc' } })
    expect(referrer.value).toBe('/cards/mtg/sets/blb')
  })

  it("strips the card modal (and its origin marker) from a list's URL, keeping list state", async () => {
    const { referrer } = await visit(
      '/cards/mtg/cards?q=bolt&page=2&card=c1&openedFrom=product:900003',
      '/cards/mtg/cards/c1',
    )
    expect(referrer.value).toBe('/cards/mtg/cards?q=bolt&page=2')
  })

  it("strips the product modal's namespaced per-item keys", async () => {
    const { referrer } = await visit(
      '/cards/mtg/sets/blb?q=box&product=900003&pq=t%3Acreature&psort=name%3Aasc&ppack=7&pcopies=3',
      '/sealed/mtg/900003',
    )
    expect(referrer.value).toBe('/cards/mtg/sets/blb?q=box')
  })

  it("strips the modal's ?game= on a :game-less route", async () => {
    const { referrer } = await visit('/u/someone/decks/7?card=c1&game=mtg', '/cards/mtg/cards/c1')
    expect(referrer.value).toBe('/u/someone/decks/7')
  })

  it('points a page hop on the same route at the previous page (card → card)', async () => {
    const { referrer } = await visit(
      '/cards/mtg/sets/blb',
      '/cards/mtg/cards/c1',
      '/cards/mtg/cards/c2',
    )
    expect(referrer.value).toBe('/cards/mtg/cards/c1')
  })

  it("restores an entry's own referrer on browser Back, not the page left", async () => {
    const { router, referrer } = await visit(
      '/cards/mtg/sets/blb',
      '/cards/mtg/cards/c1',
      '/sealed/mtg/900003',
    )
    expect(referrer.value).toBe('/cards/mtg/cards/c1')
    await back(router)
    expect(router.currentRoute.value.fullPath).toBe('/cards/mtg/cards/c1')
    expect(referrer.value).toBe('/cards/mtg/sets/blb')
  })

  it('survives a reload after opening and closing a modal', async () => {
    const { router } = await visit('/cards/mtg/sets/blb', '/sealed/mtg/900003')
    await router.push({ query: { card: 'c1' } })
    await router.push({ query: {} })
    // vue-router's own `state.back` now points at the modal URL; the stamp must win.
    expect(window.history.state.back).toBe('/sealed/mtg/900003?card=c1')
    const { referrer } = await reload()
    expect(referrer.value).toBe('/cards/mtg/sets/blb')
  })

  it('stamps through vue-router without dropping its own entry state', async () => {
    await visit('/cards/mtg/sets/blb', '/cards/mtg/cards/c1')
    const state = window.history.state
    expect(state[PAGE_REFERRER_STATE_KEY]).toBe('/cards/mtg/sets/blb')
    expect(state.back).toBe('/cards/mtg/sets/blb')
    expect(state.current).toBe('/cards/mtg/cards/c1')
    expect(typeof state.position).toBe('number')
  })

  it('derives a first-load referrer from an unstamped state.back, minus the modal', async () => {
    window.history.replaceState(
      {
        back: '/cards/mtg/sets/blb?card=c1',
        current: '/cards/mtg/cards/c1',
        forward: null,
        position: window.history.length - 1,
        replaced: true,
        scroll: null,
      },
      '',
      '/cards/mtg/cards/c1',
    )
    const { referrer } = await reload()
    expect(referrer.value).toBe('/cards/mtg/sets/blb')
  })

  it("ignores an unstamped state.back that is the same page (the modal's own entry)", async () => {
    window.history.replaceState(
      {
        back: '/sealed/mtg/900003?card=c1',
        current: '/sealed/mtg/900003',
        forward: null,
        position: window.history.length - 1,
        replaced: true,
        scroll: null,
      },
      '',
      '/sealed/mtg/900003',
    )
    const { referrer } = await reload()
    expect(referrer.value).toBeNull()
  })

  it('leaves the referrer alone when a navigation is aborted', async () => {
    const { router, referrer } = await visit('/cards/mtg/sets/blb', '/cards/mtg/cards/c1')
    await router.push('/blocked')
    expect(router.currentRoute.value.fullPath).toBe('/cards/mtg/cards/c1')
    expect(referrer.value).toBe('/cards/mtg/sets/blb')
  })

  // The guard has to matter: here the current entry is unstamped, so without it the aborted
  // first navigation would derive a referrer from `state.back` and stamp it onto an entry the
  // router never reached.
  it('records nothing when the very first navigation is aborted', async () => {
    window.history.replaceState(
      {
        back: '/cards/mtg/sets/blb',
        current: '/cards/mtg/cards/c1',
        forward: null,
        position: window.history.length - 1,
        replaced: true,
        scroll: null,
      },
      '',
      '/cards/mtg/cards/c1',
    )
    const { router, referrer } = makeRouter({ fresh: false })
    await router.push('/blocked')
    expect(router.currentRoute.value).toBe(START_LOCATION)
    expect(referrer.value).toBeNull()
    expect(PAGE_REFERRER_STATE_KEY in window.history.state).toBe(false)
  })

  it('follows a route redirect to its target, recording the page navigated from', async () => {
    const { router, referrer } = await visit('/cards/mtg/cards/c1', '/old-set')
    expect(router.currentRoute.value.fullPath).toBe('/cards/mtg/sets/blb')
    expect(referrer.value).toBe('/cards/mtg/cards/c1')
  })

  it("inherits the replaced page's referrer on a cross-page router.replace", async () => {
    const { router, referrer } = await visit('/cards/mtg/sets/blb', '/cards/mtg/cards/c1')
    await router.replace('/sealed/mtg/900003')
    // The card entry is gone from the stack; Back would land on the set, and so does the link.
    expect(referrer.value).toBe('/cards/mtg/sets/blb')
  })

  it('is null when the inherited referrer is the current page', async () => {
    const { router, referrer } = await visit('/cards/mtg/sets/blb', '/cards/mtg/cards/c1')
    await router.replace('/cards/mtg/sets/blb')
    expect(referrer.value).toBeNull()
  })

  describe('the auth flow is a detour, never a back target', () => {
    it('looks through the sign-in page', async () => {
      const { referrer } = await visit('/cards/mtg/sets/blb', '/login', '/cards/mtg/cards/c1')
      expect(referrer.value).toBe('/cards/mtg/sets/blb')
    })

    // Signing in from the card page's own "Sign in" button sends you back to the card page: its
    // back link must still be the list you came from, not the card page itself (nor null).
    it('signing in from the page itself keeps that page’s referrer', async () => {
      const { referrer } = await visit(
        '/cards/mtg/sets/blb',
        '/cards/mtg/cards/c1',
        '/login?redirect=%2Fcards%2Fmtg%2Fcards%2Fc1',
        '/cards/mtg/cards/c1',
      )
      expect(referrer.value).toBe('/cards/mtg/sets/blb')
    })

    it('points a different landing page at the page the detour started from', async () => {
      const { referrer } = await visit(
        '/cards/mtg/sets/blb',
        '/cards/mtg/cards/c1',
        '/login',
        '/sealed/mtg/900003',
      )
      expect(referrer.value).toBe('/cards/mtg/cards/c1')
    })

    // The auth guard bounces a signed-out visit to a sign-in-only page into login (from = the
    // page the user clicked on), then sign-in pushes the original target: its back link is the
    // page the user clicked from, not the login form they were bounced through.
    it('sees through the auth guard bounce to the page the user clicked from', async () => {
      const made = makeRouter({ fresh: true })
      let signedIn = false
      made.router.beforeEach((to) =>
        to.meta.requiresAuth && !signedIn
          ? { name: 'login', query: { redirect: to.fullPath } }
          : true,
      )
      await made.router.push('/cards/mtg/sets/blb')
      await made.router.push('/cards/mtg/cards/c1')
      await made.router.push('/profile')
      expect(made.router.currentRoute.value.name).toBe('login')
      signedIn = true
      await made.router.push('/profile')
      expect(made.referrer.value).toBe('/cards/mtg/cards/c1')
    })

    it('carries the detour across auth → auth hops', async () => {
      const { referrer } = await visit(
        '/cards/mtg/sets/blb',
        '/cards/mtg/cards/c1',
        '/login',
        '/register',
        '/forgot-password',
        '/login',
        '/cards/mtg/cards/c1',
      )
      expect(referrer.value).toBe('/cards/mtg/sets/blb')
    })

    it('resolves to nothing after a direct load of the sign-in page', async () => {
      const { referrer } = await visit('/login', '/cards/mtg/cards/c1')
      expect(referrer.value).toBeNull()
    })

    // The emailed one-time-token links are not guest-only. Their view scrubs `?token=` with a
    // same-path replace, then pushes the redirect: the token page must not become the target
    // (it renders "Invalid link" without its token).
    it('never targets a token page after its same-path scrub', async () => {
      const { router, referrer } = await visit(
        '/cards/mtg/sets/blb',
        '/complete-registration?token=secret&redirect=%2Fcards%2Fmtg%2Fcards%2Fc1',
      )
      await router.replace('/complete-registration?redirect=%2Fcards%2Fmtg%2Fcards%2Fc1')
      await router.push('/cards/mtg/cards/c1')
      expect(referrer.value).toBe('/cards/mtg/sets/blb')
    })

    it('falls back to nothing when the token link was opened directly', async () => {
      const { router, referrer } = await visit('/complete-registration?token=secret')
      await router.replace('/complete-registration')
      await router.push('/cards/mtg/cards/c1')
      expect(referrer.value).toBeNull()
    })

    it('resolves the detour on a replace out of the flow', async () => {
      const { router, referrer } = await visit(
        '/cards/mtg/sets/blb',
        '/cards/mtg/cards/c1',
        '/login',
      )
      await router.replace('/cards/mtg/cards/c1')
      expect(referrer.value).toBe('/cards/mtg/sets/blb')
      // ...and the resolved entry no longer carries the auth entry's detour.
      expect(window.history.state[PAGE_DETOUR_STATE_KEY]).toBeNull()
    })

    it('keeps the detour across a reload of the sign-in page', async () => {
      await visit('/cards/mtg/sets/blb', '/cards/mtg/cards/c1', '/login')
      const { router, referrer } = await reload()
      await router.push('/cards/mtg/cards/c1')
      expect(referrer.value).toBe('/cards/mtg/sets/blb')
    })

    it('restores each entry on Back/Forward through the detour', async () => {
      const { router, referrer } = await visit(
        '/cards/mtg/sets/blb',
        '/cards/mtg/cards/c1',
        '/login',
        '/cards/mtg/cards/c1',
      )
      expect(referrer.value).toBe('/cards/mtg/sets/blb')
      await back(router)
      expect(router.currentRoute.value.name).toBe('login')
      await back(router)
      expect(router.currentRoute.value.fullPath).toBe('/cards/mtg/cards/c1')
      expect(referrer.value).toBe('/cards/mtg/sets/blb')
      await forward(router)
      expect(router.currentRoute.value.name).toBe('login')
      await forward(router)
      expect(router.currentRoute.value.fullPath).toBe('/cards/mtg/cards/c1')
      expect(referrer.value).toBe('/cards/mtg/sets/blb')
    })
  })

  it('is idempotent per router', () => {
    const { router, referrer } = makeRouter({ fresh: true })
    expect(trackPageReferrer(router)).toBe(referrer)
  })

  it('works under memory history (as many unit tests use)', async () => {
    const router = createRouter({ history: createMemoryHistory(), routes })
    const referrer = trackPageReferrer(router)
    await router.push('/cards/mtg/sets/blb')
    expect(referrer.value).toBeNull()
    await router.push('/sealed/mtg/900003')
    await router.push({ query: { card: 'c1' } })
    await router.push({ query: {} })
    expect(referrer.value).toBe('/cards/mtg/sets/blb')
  })
})
