import { describe, it, expect, vi, afterEach, beforeAll } from 'vitest'

import { flushPromises, mount } from '@vue/test-utils'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { createMemoryHistory, createRouter } from 'vue-router'
import type { Game } from '@/lib/api'
import { NAV, groupWarmTargets, resolveGroup, type NavRoot } from '@/lib/nav'
import MainNav from '../MainNav.vue'

// Every menu in the real registry is one group, so the template's multi-group (two-column)
// branch is reached only through this override: `NAV` is read through a getter, and a test
// that sets `navState.override` renders that tree instead of the real one.
const navState = vi.hoisted(() => ({ override: null as readonly NavRoot[] | null }))
vi.mock('@/lib/nav', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/nav')>()
  return {
    ...actual,
    get NAV() {
      return navState.override ?? actual.NAV
    },
  }
})

// Spy on chunk warming so a test can compare what a panel warms with what it renders.
const prefetch = vi.hoisted(() => ({ calls: [] as string[] }))
vi.mock('@/lib/prefetch', () => ({
  prefetchRouteChunks: (_router: unknown, to: string) => {
    prefetch.calls.push(to)
  },
}))

// reka-ui's navigation-menu viewport measures its content with ResizeObserver, which
// jsdom doesn't implement — stub it so opening a menu doesn't throw.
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
      { path: '/keywords', component: { template: '<div />' } },
      { path: '/keywords/:game', component: { template: '<div />' } },
      { path: '/collection', component: { template: '<div />' } },
      { path: '/collection/:game', component: { template: '<div />' } },
      { path: '/decks', component: { template: '<div />' } },
      { path: '/decks/:game', component: { template: '<div />' } },
      { path: '/scan', component: { template: '<div />' } },
      { path: '/wishlist', component: { template: '<div />' } },
      { path: '/wishlist/:game', component: { template: '<div />' } },
      { path: '/tools', component: { template: '<div />' } },
      { path: '/tools/:game', component: { template: '<div />' } },
      { path: '/tools/:game/:tool', component: { template: '<div />' } },
      { path: '/docs', component: { template: '<div />' } },
    ],
  })
}

async function mountNav(games: Game[] = []) {
  const router = makeRouter()
  router.push('/')
  await router.isReady()
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  // Seed the cache so `games` is populated synchronously (no network in tests).
  queryClient.setQueryData(['games'], { data: games })
  return mount(MainNav, {
    global: { plugins: [router, [VueQueryPlugin, { queryClient }]] },
  })
}

const MTG: Game = {
  id: 'mtg',
  name: 'Magic: The Gathering',
  publisher: 'Wizards',
  data_source: 'scryfall',
}

/** The trigger button whose text contains `label`. */
function trigger(wrapper: Awaited<ReturnType<typeof mountNav>>, label: string) {
  const button = wrapper.findAll('button').find((b) => b.text().includes(label))
  expect(button, `expected a "${label}" trigger`).toBeTruthy()
  return button!
}

/** Whether any trigger button carries `label` — the negative half of the pin below. */
function hasTrigger(wrapper: Awaited<ReturnType<typeof mountNav>>, label: string) {
  return wrapper.findAll('button').some((b) => b.text().includes(label))
}

/** The menu roots, swept from the registry so a third one is covered without an edit. */
const MENU_ROOTS = NAV.filter((root) => root.kind === 'menu')

/** Every href a menu root's registry entry says it should render, for the given games. */
function expectedHrefs(root: (typeof MENU_ROOTS)[number], games: Game[] = [MTG]): string[] {
  return root.groups.flatMap((group) => groupWarmTargets(resolveGroup(group, games)))
}

/** The open panel's hrefs, in DOM order. */
function panelHrefs(wrapper: Awaited<ReturnType<typeof mountNav>>): string[] {
  return wrapper
    .find('[data-slot="navigation-menu-content"]')
    .findAll('a')
    .map((a) => a.attributes('href') ?? '')
}

async function openPanel(wrapper: Awaited<ReturnType<typeof mountNav>>, label: string) {
  await trigger(wrapper, label).trigger('click')
  await flushPromises()
}

describe('MainNav', () => {
  it('shows Browse, Your library and Tools triggers, then a bare API link', async () => {
    const wrapper = await mountNav()
    const triggers = wrapper.findAll('button[data-slot="navigation-menu-trigger"]')
    expect(triggers.map((button) => button.text())).toEqual(['Browse', 'Your library', 'Tools'])

    // One trigger per job, not one per destination: the old per-item triggers stay gone.
    expect(hasTrigger(wrapper, 'Products')).toBe(false)
    expect(hasTrigger(wrapper, 'Collection')).toBe(false)
    expect(hasTrigger(wrapper, 'Wish list')).toBe(false)
  })

  it('links to the API docs directly (no dropdown)', async () => {
    const wrapper = await mountNav()
    const docs = wrapper.find('a[href="/docs"]')
    expect(docs.exists()).toBe(true)
    expect(docs.text()).toContain('API')
  })

  // The assertion that keeps this component honest. It compares the rendered anchors
  // against the registry's own resolved tree rather than a hand-written list of hrefs —
  // a fourth copy of the IA in a spec file would drift exactly the way the three
  // hand-written navs did. A destination added to `lib/nav.ts` is asserted here for
  // free; one silently dropped from (or duplicated in) the template fails here. Both the
  // one-game tree and the degraded no-games tree (every item a landing row) are swept.
  for (const root of MENU_ROOTS) {
    for (const games of [[MTG], []]) {
      it(`renders exactly the ${root.label} panel's links (${games.length} games)`, async () => {
        const wrapper = await mountNav(games)
        await openPanel(wrapper, root.label)

        const hrefs = expectedHrefs(root, games)
        expect(hrefs.length).toBeGreaterThan(0)
        expect(panelHrefs(wrapper)).toEqual(hrefs)
      })
    }
  }

  it('warms exactly the links the opened panel renders', async () => {
    const wrapper = await mountNav([MTG])
    for (const root of MENU_ROOTS) {
      prefetch.calls.length = 0
      await openPanel(wrapper, root.label)
      expect([...new Set(prefetch.calls)].sort()).toEqual([...panelHrefs(wrapper)].sort())
    }
  })

  it('keeps the catalog under Browse and your own stuff under Your library', async () => {
    const wrapper = await mountNav([MTG])

    await openPanel(wrapper, 'Browse')
    let panel = wrapper.find('[data-slot="navigation-menu-content"]')
    expect(panel.exists()).toBe(true)
    // One group = one column with no heading: the trigger already names it.
    expect(panel.findAll('[data-nav-group]')).toHaveLength(1)
    expect(panel.text()).not.toContain('Catalog')
    expect(panel.find('a[href="/cards/mtg"]').exists()).toBe(true)
    expect(panel.find('a[href="/keywords/mtg"]').exists()).toBe(true)
    expect(panel.find('a[href="/collection/mtg"]').exists()).toBe(false)
    expect(panel.find('a[href="/scan"]').exists()).toBe(false)

    await openPanel(wrapper, 'Your library')
    panel = wrapper.find('[data-slot="navigation-menu-content"]')
    expect(panel.findAll('[data-nav-group]')).toHaveLength(1)
    expect(panel.find('a[href="/collection/mtg"]').exists()).toBe(true)
    expect(panel.find('a[href="/decks/mtg"]').exists()).toBe(true)
    expect(panel.find('a[href="/wishlist/mtg"]').exists()).toBe(true)
    expect(panel.find('a[href="/scan"]').exists()).toBe(true)
    expect(panel.find('a[href="/cards/mtg"]').exists()).toBe(false)
  })

  describe('a multi-group menu', () => {
    afterEach(() => {
      navState.override = null
    })

    it('renders one headed column per group', async () => {
      // The two real one-group menus merged into one root, so the generic two-column branch
      // stays covered while no real root has two groups.
      const menus = NAV.filter((root) => root.kind === 'menu')
      const merged: NavRoot = {
        kind: 'menu',
        id: 'merged',
        label: 'Merged',
        icon: menus[0]!.icon,
        groups: menus.slice(0, 2).flatMap((root) => root.groups),
      }
      navState.override = [merged]
      const wrapper = await mountNav([MTG])
      await openPanel(wrapper, 'Merged')

      const panel = wrapper.find('[data-slot="navigation-menu-content"]')
      const columns = panel.findAll('[data-nav-group]')
      expect(columns).toHaveLength(2)
      expect(panel.find('.grid-cols-2').exists()).toBe(true)
      expect(columns[0]!.text()).toContain('Catalog')
      expect(columns[1]!.text()).toContain('Your library')
      expect(columns[0]!.find('a[href="/cards/mtg"]').exists()).toBe(true)
      expect(columns[1]!.find('a[href="/collection/mtg"]').exists()).toBe(true)
      expect(columns[0]!.find('a[href="/collection/mtg"]').exists()).toBe(false)
      expect(columns[1]!.find('a[href="/cards/mtg"]').exists()).toBe(false)
      // Each column names the game once, with its own heading id.
      const headingIds = panel
        .findAll('ul[aria-labelledby]')
        .map((ul) => ul.attributes('aria-labelledby'))
      expect(new Set(headingIds).size).toBe(headingIds.length)
    })
  })

  it('names the game once and labels each row by its item', async () => {
    const wrapper = await mountNav([MTG])
    await openPanel(wrapper, 'Browse')

    // The game used to be repeated under every item ("Cards / Magic: The Gathering",
    // "Sealed products / Magic: The Gathering", …). It is one heading now, labelling the
    // list of rows beneath it, and each row carries its item's name.
    const panel = wrapper.find('[data-slot="navigation-menu-content"]')
    expect(panel.text().split(MTG.name)).toHaveLength(2)
    const list = panel.find('ul[aria-labelledby]')
    const heading = panel.find(`#${list.attributes('aria-labelledby')}`)
    expect(heading.text()).toBe(MTG.name)
    // A plain label, not a control: there is no per-game hub to link it to.
    expect(heading.element.tagName).toBe('P')
    expect(list.find('a[href="/cards/mtg"]').text()).toBe('Cards')
    expect(list.find('a[href="/sealed/mtg"]').text()).toBe('Sealed products')
    expect(list.find('a[href="/keywords/mtg"]').text()).toBe('Keyword glossary')
    expect(list.find('a[href="/cards/mtg"] svg').exists()).toBe(true)
    // The all-games landing is not a row of its own beside them.
    expect(panel.find('a[href="/cards"]').exists()).toBe(false)
  })

  it('links Scan on its own, outside the game section', async () => {
    const wrapper = await mountNav([MTG])
    await openPanel(wrapper, 'Your library')

    const panel = wrapper.find('[data-slot="navigation-menu-content"]')
    const section = panel.find('ul[aria-labelledby]')
    expect(section.find('a[href="/collection/mtg"]').text()).toBe('Collection')
    expect(section.find('a[href="/scan"]').exists()).toBe(false)
    expect(panel.find('a[href="/scan"]').text()).toBe('Scan cards')
  })

  it('falls back to one landing row per item while no game is known', async () => {
    const wrapper = await mountNav([])
    await openPanel(wrapper, 'Browse')

    const panel = wrapper.find('[data-slot="navigation-menu-content"]')
    expect(panel.find('ul[aria-labelledby]').exists()).toBe(false)
    expect(panel.find('a[href="/cards"]').text()).toBe('Cards')
    expect(panel.find('a[href="/keywords"]').text()).toBe('Keyword glossary')
  })

  it('expands Tools to each tool plus a muted "All tools" index row', async () => {
    const wrapper = await mountNav([MTG])
    await openPanel(wrapper, 'Tools')

    const life = wrapper.find('a[href="/tools/mtg/life"]')
    expect(life.text()).toBe('Life counter')
    expect(life.find('svg').exists()).toBe(true)
    // The stage chip rides the row it tags.
    expect(wrapper.find('a[href="/tools/mtg/play"]').text()).toContain('Alpha')
    expect(wrapper.find('a[href="/tools/mtg/life"]').text()).not.toContain('Alpha')

    // `kind: 'index'` renders muted, so the "…and the rest" row reads as a footnote to
    // the tools above it rather than a peer of them. The game is the heading above it, so
    // the row doesn't name it again.
    const index = wrapper.find('a[href="/tools/mtg"]')
    expect(index.text()).toBe('All tools')
    expect(index.classes()).toContain('text-muted-foreground')
    // Its game's rows cover the Tools item, so the all-games landing isn't a row.
    expect(wrapper.find('a[href="/tools"]').exists()).toBe(false)
  })
})
