import { afterEach, describe, expect, it } from 'vitest'
import { createMemoryHistory, createRouter, createWebHistory, type Router } from 'vue-router'
import { PAGE_REFERRER_STATE_KEY, trackPageReferrer } from '@/router/pageReferrer'

const view = { template: '<div />' }
const routes = [
  { path: '/', name: 'home', component: view },
  { path: '/cards/:game/cards', name: 'game-cards', component: view },
  { path: '/cards/:game/sets/:code', name: 'set', component: view },
  { path: '/cards/:game/cards/:id', name: 'card', component: view },
  { path: '/sealed/:game/:id', name: 'sealed-product', component: view },
  // A `:game`-less route: the modal carries its game in `?game=` here.
  { path: '/u/:handle/decks/:id', name: 'public-deck', component: view },
  { path: '/login', name: 'login', component: view, meta: { requiresGuest: true } },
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

// Browser Back: wait for the router to finish the popstate-driven navigation.
function back(router: Router) {
  return new Promise<void>((resolve) => {
    const stop = router.afterEach(() => {
      stop()
      resolve()
    })
    window.history.back()
  })
}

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

  it('looks through a guest-only detour (the sign-in page)', async () => {
    const { referrer } = await visit('/cards/mtg/sets/blb', '/login', '/cards/mtg/cards/c1')
    expect(referrer.value).toBe('/cards/mtg/sets/blb')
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
