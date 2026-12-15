import { describe, it, expect, vi, afterEach, beforeAll } from 'vitest'

import { flushPromises, mount } from '@vue/test-utils'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { createMemoryHistory, createRouter } from 'vue-router'
import type { Game } from '@/lib/api'
import { NAV, itemWarmTargets, resolveItem, type NavRoot } from '@/lib/nav'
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

/** Every href a menu root's registry entry says it should render, for one game. */
function expectedHrefs(root: (typeof MENU_ROOTS)[number]): string[] {
  return root.groups.flatMap((group) =>
    group.items.flatMap((item) => itemWarmTargets(resolveItem(item, [MTG]))),
  )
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
  // free; one silently dropped from the template fails here.
  for (const root of MENU_ROOTS) {
    it(`renders every registry destination under the ${root.label} panel`, async () => {
      const wrapper = await mountNav([MTG])
      await openPanel(wrapper, root.label)

      const hrefs = expectedHrefs(root)
      expect(hrefs.length).toBeGreaterThan(0)
      for (const href of hrefs) {
        expect(wrapper.find(`a[href="${href}"]`).exists(), `${root.id} → ${href}`).toBe(true)
      }
    })
  }

  it('keeps the catalog under Browse and your own stuff under Your library', async () => {
    const wrapper = await mountNav([MTG])

    await openPanel(wrapper, 'Browse')
    let panel = wrapper.find('[data-slot="navigation-menu-content"]')
    expect(panel.exists()).toBe(true)
    // One group = one column with no heading: the trigger already names it.
    expect(panel.findAll('ul')).toHaveLength(1)
    expect(panel.text()).not.toContain('Catalog')
    expect(panel.find('a[href="/cards"]').exists()).toBe(true)
    expect(panel.find('a[href="/keywords"]').exists()).toBe(true)
    expect(panel.find('a[href="/collection"]').exists()).toBe(false)
    expect(panel.find('a[href="/scan"]').exists()).toBe(false)

    await openPanel(wrapper, 'Your library')
    panel = wrapper.find('[data-slot="navigation-menu-content"]')
    expect(panel.findAll('ul')).toHaveLength(1)
    expect(panel.find('a[href="/collection"]').exists()).toBe(true)
    expect(panel.find('a[href="/decks"]').exists()).toBe(true)
    expect(panel.find('a[href="/wishlist"]').exists()).toBe(true)
    expect(panel.find('a[href="/scan"]').exists()).toBe(true)
    expect(panel.find('a[href="/cards"]').exists()).toBe(false)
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
      const columns = panel.findAll('ul')
      expect(columns).toHaveLength(2)
      expect(panel.find('.grid-cols-2').exists()).toBe(true)
      expect(columns[0]!.text()).toContain('Catalog')
      expect(columns[1]!.text()).toContain('Your library')
      expect(columns[0]!.find('a[href="/cards"]').exists()).toBe(true)
      expect(columns[1]!.find('a[href="/collection"]').exists()).toBe(true)
      expect(columns[0]!.find('a[href="/collection"]').exists()).toBe(false)
      expect(columns[1]!.find('a[href="/cards"]').exists()).toBe(false)
    })
  })

  it('names each landing row after its own item, so the rows are told apart', async () => {
    const wrapper = await mountNav([MTG])
    await openPanel(wrapper, 'Browse')

    // These rows used to read "Browse all games" / "All collections", which was fine while
    // each item had its own heading above it. Grouping the items by Catalog / Your library
    // took those headings away and left three Catalog rows all saying "Browse all games" —
    // indistinguishable. The landing row carries the item's own name now, which is also
    // exactly what the drawer renders, so the two surfaces read the same.
    expect(wrapper.find('a[href="/cards"]').text()).toContain('Cards')
    expect(wrapper.find('a[href="/sealed"]').text()).toContain('Sealed products')
    expect(wrapper.find('a[href="/keywords"]').text()).toContain('Keyword glossary')
    // The per-game expansion under a landing is still one row per game.
    expect(wrapper.find('a[href="/cards/mtg"]').text()).toContain(MTG.name)

    await openPanel(wrapper, 'Your library')
    expect(wrapper.find('a[href="/collection"]').text()).toContain('Collection')
    expect(wrapper.find('a[href="/decks"]').text()).toContain('Decks')
  })

  it('expands Tools to each tool plus its muted per-game index row', async () => {
    const wrapper = await mountNav([MTG])
    await openPanel(wrapper, 'Tools')

    expect(wrapper.find('a[href="/tools"]').text()).toContain('Tools')
    const life = wrapper.find('a[href="/tools/mtg/life"]')
    expect(life.exists()).toBe(true)
    expect(life.text()).toContain('Life counter')

    // `kind: 'index'` renders muted, so the "…and the rest" row reads as a footnote to
    // the tools above it rather than a peer of them.
    const index = wrapper.find('a[href="/tools/mtg"]')
    expect(index.text()).toContain(`All ${MTG.name} tools`)
    expect(index.classes()).toContain('text-muted-foreground')
  })
})
