import { describe, it, expect, vi, beforeAll } from 'vitest'

import { flushPromises, mount } from '@vue/test-utils'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { createMemoryHistory, createRouter } from 'vue-router'
import type { Game } from '@/lib/api'
import { NAV, groupWarmTargets, resolveGroup } from '@/lib/nav'
import MobileNav from '../MobileNav.vue'

// Spy on chunk warming so a test can compare what the drawer warms with what it renders.
const prefetch = vi.hoisted(() => ({ calls: [] as string[] }))
vi.mock('@/lib/prefetch', () => ({
  prefetchRouteChunks: (_router: unknown, to: string) => {
    prefetch.calls.push(to)
  },
}))

// reka-ui's primitives lean on ResizeObserver (for positioning), which jsdom
// doesn't implement — stub it so opening the drawer doesn't throw.
beforeAll(() => {
  vi.stubGlobal(
    'ResizeObserver',
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  )
})

function makeRouter() {
  return createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/', component: { template: '<div />' } },
      { path: '/cards', component: { template: '<div />' } },
      { path: '/cards/:game', component: { template: '<div />' } },
      { path: '/sealed', component: { template: '<div />' } },
      { path: '/sealed/:game', component: { template: '<div />' } },
      { path: '/collection', component: { template: '<div />' } },
      { path: '/collection/:game', component: { template: '<div />' } },
      { path: '/wishlist', component: { template: '<div />' } },
      { path: '/wishlist/:game', component: { template: '<div />' } },
      { path: '/keywords', component: { template: '<div />' } },
      { path: '/keywords/:game', component: { template: '<div />' } },
      { path: '/decks', component: { template: '<div />' } },
      { path: '/decks/:game', component: { template: '<div />' } },
      { path: '/tools', component: { template: '<div />' } },
      { path: '/tools/:game', component: { template: '<div />' } },
      { path: '/tools/:game/:tool', component: { template: '<div />' } },
      { path: '/scan', component: { template: '<div />' } },
      { path: '/docs', component: { template: '<div />' } },
    ],
  })
}

async function mountNav(games: Game[] = [], startAt = '/') {
  const router = makeRouter()
  router.push(startAt)
  await router.isReady()
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  // Seed the cache so `games` is populated synchronously (no network in tests).
  queryClient.setQueryData(['games'], { data: games })
  // Attach to the document so the drawer's teleported content is queryable.
  return mount(MobileNav, {
    attachTo: document.body,
    // The trigger is the caller's (the tab bar's "More").
    slots: { default: '<button type="button">More</button>' },
    global: { plugins: [router, [VueQueryPlugin, { queryClient }]] },
  })
}

async function openDrawer(wrapper: Awaited<ReturnType<typeof mountNav>>) {
  await wrapper.find('button').trigger('click')
  await flushPromises()
}

// Clicks a teleported anchor the way a real tap does. jsdom's HTMLElement.click()
// would navigate; dispatching a plain (non-modified, left-button) click bubbles to the
// drawer's delegated handler AND is handled by RouterLink.
async function clickAnchor(href: string) {
  const anchor = Array.from(document.querySelectorAll('a')).find(
    (a) => a.getAttribute('href') === href,
  )
  expect(anchor, `anchor ${href} should be in the open drawer`).toBeTruthy()
  anchor!.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, button: 0 }))
  await flushPromises()
}

const MTG: Game = {
  id: 'mtg',
  name: 'Magic: The Gathering',
  publisher: 'Wizards',
  data_source: 'scryfall',
}

/** Every href the registry resolves to for these games — the menus' groups plus the bare
 * link roots, which is everything the drawer renders (scroll region and footer together). */
function expectedHrefs(games: Game[]): string[] {
  return NAV.flatMap((root) =>
    root.kind === 'link'
      ? [root.item.landing]
      : root.groups.flatMap((group) => groupWarmTargets(resolveGroup(group, games))),
  )
}

const drawerHrefs = () =>
  Array.from(document.querySelectorAll('[role="dialog"] a')).map((a) => a.getAttribute('href'))

/** The drawer's scrolling region. */
const scrollRegion = () => document.querySelector('nav[aria-label="Main navigation"]')!

describe('MobileNav', () => {
  it('makes the slotted control an accessible dialog trigger', async () => {
    const wrapper = await mountNav()
    const trigger = wrapper.find('button')
    expect(trigger.text()).toBe('More')
    expect(trigger.attributes('aria-haspopup')).toBe('dialog')
    expect(trigger.attributes('aria-expanded')).toBe('false')
    wrapper.unmount()
  })

  for (const games of [[MTG], []]) {
    it(`renders exactly the registry's resolved links (${games.length} games)`, async () => {
      const wrapper = await mountNav(games)
      await openDrawer(wrapper)

      // Registry-driven on purpose: a hand-written href list here would be a fifth copy of
      // the IA — exactly what `lib/nav.ts` exists to end — and would go stale the moment a
      // destination is added. `resolveGroup` + `groupWarmTargets` is the same tree the
      // drawer's template and its prefetch warming both derive from, so this pins that every
      // resolved link reaches the DOM exactly once. `/scan` and `/docs` render in the pinned
      // footer rather than the scrolling region, which is why this sweeps the whole drawer.
      expect([...drawerHrefs()].sort()).toEqual([...expectedHrefs(games)].sort())
      wrapper.unmount()
    })
  }

  it('warms exactly the links it renders', async () => {
    prefetch.calls.length = 0
    const wrapper = await mountNav([MTG])
    await openDrawer(wrapper)
    expect([...new Set(prefetch.calls)].sort()).toEqual([...drawerHrefs()].sort() as string[])
    wrapper.unmount()
  })

  it('names the game once per zone, over rows labelled by item', async () => {
    const wrapper = await mountNav([MTG])
    await openDrawer(wrapper)

    const lists = Array.from(scrollRegion().querySelectorAll('ul[aria-labelledby]'))
    // One game section per zone: Catalog, Your library, Tools.
    expect(lists).toHaveLength(3)
    const ids = lists.map((ul) => ul.getAttribute('aria-labelledby')!)
    expect(new Set(ids).size).toBe(3)
    for (const id of ids) expect(document.getElementById(id)?.textContent?.trim()).toBe(MTG.name)
    expect(scrollRegion().textContent!.split(MTG.name)).toHaveLength(4)

    const [catalog, library, tools] = lists
    expect(catalog!.querySelector('a[href="/cards/mtg"]')?.textContent?.trim()).toBe('Cards')
    expect(catalog!.querySelector('a[href="/cards/mtg"] svg')).toBeTruthy()
    expect(library!.querySelector('a[href="/collection/mtg"]')?.textContent?.trim()).toBe(
      'Collection',
    )
    expect(tools!.querySelector('a[href="/tools/mtg/life"]')?.textContent?.trim()).toBe(
      'Life counter',
    )
    expect(tools!.querySelector('a[href="/tools/mtg/play"]')?.textContent).toContain('Alpha')
    const index = tools!.querySelector('a[href="/tools/mtg"]')!
    expect(index.textContent?.trim()).toBe('All tools')
    // Muted only while it isn't the current page, so the active treatment's own text colour
    // is never contested by a second colour utility.
    expect(index.classList.contains('[&:not([aria-current])]:text-muted-foreground')).toBe(true)
    expect(index.classList.contains('text-muted-foreground')).toBe(false)

    // The all-games landings aren't rows beside the game's rows.
    expect(document.querySelector('a[href="/cards"]')).toBeNull()
    expect(document.querySelector('a[href="/tools"]')).toBeNull()
    wrapper.unmount()
  })

  it('pins Scan in the footer and leaves it out of the scroll region', async () => {
    const wrapper = await mountNav([MTG])
    await openDrawer(wrapper)

    expect(document.querySelectorAll('a[href="/scan"]')).toHaveLength(1)
    expect(scrollRegion().querySelector('a[href="/scan"]')).toBeNull()
    wrapper.unmount()
  })

  it('falls back to one landing row per item while no game is known', async () => {
    const wrapper = await mountNav([])
    await openDrawer(wrapper)

    expect(scrollRegion().querySelector('ul[aria-labelledby]')).toBeNull()
    expect(scrollRegion().querySelector('a[href="/cards"]')?.textContent?.trim()).toBe('Cards')
    expect(scrollRegion().querySelector('a[href="/tools"]')?.textContent?.trim()).toBe('Tools')
    // Scan still lives in the footer only.
    expect(scrollRegion().querySelector('a[href="/scan"]')).toBeNull()
    expect(document.querySelector('a[href="/scan"]')).toBeTruthy()
    wrapper.unmount()
  })

  it('has no Alerts link — it moved to UserMenu', async () => {
    // The one deliberate removal in the nav consolidation: /alerts is account-scoped
    // notification *settings*, so it lives in UserMenu, which renders at every width
    // (AppHeader). Named failing test rather than a silent absence,
    // because re-adding it by reflex is the likely mistake.
    const wrapper = await mountNav([MTG])
    await openDrawer(wrapper)

    expect(document.querySelector('a[href="/alerts"]')).toBeNull()
    wrapper.unmount()
  })

  it('closes the drawer when a link is clicked', async () => {
    const wrapper = await mountNav([MTG])
    await openDrawer(wrapper)
    expect(document.querySelector('[role="dialog"]')).toBeTruthy()

    await clickAnchor('/cards/mtg')

    // The Sheet is a dialog and does not auto-close on link activation — the component's
    // delegated click handler (plus a route watcher) must close it.
    expect(document.querySelector('[role="dialog"]')).toBeNull()
    wrapper.unmount()
  })

  it('closes the drawer when tapping the already-active route', async () => {
    // Start ON /cards/mtg: clicking its own link fires no route change, so the route
    // watcher alone would leave the drawer stuck open — only the delegated click
    // handler closes it. This is the regression a watcher-only rewrite would cause.
    const wrapper = await mountNav([MTG], '/cards/mtg')
    await openDrawer(wrapper)
    expect(document.querySelector('[role="dialog"]')).toBeTruthy()

    await clickAnchor('/cards/mtg')

    expect(document.querySelector('[role="dialog"]')).toBeNull()
    wrapper.unmount()
  })
})
