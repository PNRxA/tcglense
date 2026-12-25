import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest'

import { flushPromises, mount } from '@vue/test-utils'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { createMemoryHistory, createRouter } from 'vue-router'
import type { Game } from '@/lib/api'
import { HOME_LINK, NAV, groupWarmTargets, resolveGroup, type NavRoot } from '@/lib/nav'
import AppSidebar from '../AppSidebar.vue'

// Every menu in the real registry is one group, so the multi-group branch is reached only
// through this override: `NAV` is read through a getter, and a test that sets
// `navState.override` renders that tree instead of the real one.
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

// Spy on chunk warming so a test can compare what a row warms with what it links.
const prefetch = vi.hoisted(() => ({ calls: [] as string[] }))
vi.mock('@/lib/prefetch', () => ({
  prefetchRouteChunks: (_router: unknown, to: string) => {
    prefetch.calls.push(to)
  },
}))

const MTG: Game = {
  id: 'mtg',
  name: 'Magic: The Gathering',
  publisher: 'Wizards',
  data_source: 'scryfall',
}
const PKM: Game = { ...MTG, id: 'pkm', name: 'Pokémon' }

async function mountSidebar(games: Game[] = [MTG], startAt = '/', attachTo?: HTMLElement) {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/:rest(.*)*', component: { template: '<div />' } }],
  })
  router.push(startAt)
  await router.isReady()
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  // Seed the cache so `games` is populated synchronously (no network in tests).
  queryClient.setQueryData(['games'], { data: games })
  return mount(AppSidebar, {
    attachTo,
    global: { plugins: [router, [VueQueryPlugin, { queryClient }]] },
  })
}

type Sidebar = Awaited<ReturnType<typeof mountSidebar>>
const hrefs = (wrapper: Sidebar) => wrapper.findAll('a').map((a) => a.attributes('href'))
const link = (wrapper: Sidebar, href: string) => wrapper.get(`a[href="${href}"]`)
const current = (wrapper: Sidebar) =>
  wrapper.findAll('[aria-current]').map((a) => [a.attributes('href'), a.attributes('aria-current')])

/** What the registry says the sidebar should link, in order — derived, never a hand-written
 * list: a second copy of the IA in a spec would drift the way the hand-written navs did. */
const expectedHrefs = (games: Game[]) => [
  HOME_LINK.to,
  ...NAV.flatMap((root) =>
    root.kind === 'link'
      ? [root.item.landing]
      : root.groups.flatMap((group) => groupWarmTargets(resolveGroup(group, games))),
  ),
]

describe('AppSidebar', () => {
  afterEach(() => {
    navState.override = null
    prefetch.calls.length = 0
  })

  for (const games of [[MTG], [MTG, PKM], []]) {
    it(`renders exactly the registry's links, in order (${games.length} games)`, async () => {
      expect(hrefs(await mountSidebar(games))).toEqual(expectedHrefs(games))
    })
  }

  it('warms exactly the link hovered or focused', async () => {
    const wrapper = await mountSidebar()
    for (const anchor of wrapper.findAll('a')) {
      prefetch.calls.length = 0
      await anchor.trigger('pointerenter')
      await anchor.trigger('focusin')
      expect(new Set(prefetch.calls)).toEqual(new Set([anchor.attributes('href')]))
    }
  })

  it('gives every link an icon and an accessible name, which is all the rail shows', async () => {
    for (const anchor of (await mountSidebar()).findAll('a')) {
      expect(anchor.find('svg[aria-hidden="true"]').exists()).toBe(true)
      // Hidden visually below lg, never with `hidden`, which would unname the icon.
      const label = anchor.get('span')
      expect(label.text()).not.toBe('')
      expect(label.classes()).toContain('sr-only')
    }
  })

  it('heads each group with its menu and labels its list by it', async () => {
    const wrapper = await mountSidebar()
    const groups = wrapper.findAll('[data-nav-group]')
    expect(groups.map((group) => group.get('p').text())).toEqual([
      'Browse',
      'Your library',
      'Tools',
    ])
    for (const list of wrapper.findAll('ul')) {
      const heading = wrapper.find(`[id="${list.attributes('aria-labelledby')}"]`)
      expect(heading.exists()).toBe(true)
    }
    const [browse, library] = groups
    expect(browse!.find('a[href="/cards/mtg"]').text()).toBe('Cards')
    expect(browse!.find('a[href="/collection/mtg"]').exists()).toBe(false)
    expect(library!.find('a[href="/collection/mtg"]').exists()).toBe(true)
    expect(library!.find('a[href="/scan"]').text()).toBe('Scan cards')
    // One game needs no naming: every row is about it.
    expect(wrapper.text()).not.toContain(MTG.name)
  })

  it('names each game over its own list when there are several', async () => {
    const wrapper = await mountSidebar([MTG, PKM])
    const lists = wrapper.findAll('[data-nav-group]')[0]!.findAll('ul')
    const headings = lists.map((list) =>
      list
        .attributes('aria-labelledby')!
        .split(' ')
        .map((id) => wrapper.get(`[id="${id}"]`).text()),
    )
    expect(headings).toEqual([
      ['Browse', MTG.name],
      ['Browse', PKM.name],
    ])
    expect(lists[0]!.find('a[href="/cards/mtg"]').exists()).toBe(true)
    expect(lists[1]!.find('a[href="/cards/pkm"]').exists()).toBe(true)
    // A heading id per list, never shared.
    const ids = wrapper.findAll('p[id]').map((p) => p.attributes('id'))
    expect(new Set(ids).size).toBe(ids.length)
  })

  it("heads a multi-group menu's groups by their own labels", async () => {
    const menus = NAV.filter((root) => root.kind === 'menu')
    navState.override = [
      {
        kind: 'menu',
        id: 'merged',
        label: 'Merged',
        icon: menus[0]!.icon,
        groups: menus.slice(0, 2).flatMap((root) => root.groups),
      },
    ]
    const wrapper = await mountSidebar()
    expect(wrapper.findAll('[data-nav-group]').map((g) => g.get('p').text())).toEqual([
      'Catalog',
      'Your library',
    ])
  })

  it('marks the exact page, or the destination a deeper page belongs to', async () => {
    expect(current(await mountSidebar([MTG], '/'))).toEqual([['/', 'page']])
    expect(current(await mountSidebar([MTG], '/cards/mtg'))).toEqual([['/cards/mtg', 'page']])
    expect(current(await mountSidebar([MTG], '/cards/mtg/cards/abc'))).toEqual([
      ['/cards/mtg', 'true'],
    ])
    expect(current(await mountSidebar([MTG], '/profile'))).toEqual([])
  })

  it('tags a tool with its stage and mutes the "All tools" row until it is current', async () => {
    const wrapper = await mountSidebar()
    expect(link(wrapper, '/tools/mtg/play').text()).toContain('Alpha')
    expect(link(wrapper, '/tools/mtg/life').text()).toBe('Life counter')
    const index = link(wrapper, '/tools/mtg')
    expect(index.text()).toBe('All tools')
    expect(index.classes()).toContain('[&:not([aria-current])]:text-muted-foreground')
  })
})

describe("AppSidebar's full menu over the icon rail", () => {
  // The rail's media query: jsdom has none, so the tests drive its `change` by hand.
  const media = { listeners: new Set<(event: { matches: boolean }) => void>() }
  let wrapper: Sidebar | undefined

  beforeAll(() => {
    vi.stubGlobal('matchMedia', () => ({
      matches: true,
      addEventListener: (_: string, fn: () => void) => media.listeners.add(fn),
      removeEventListener: (_: string, fn: () => void) => media.listeners.delete(fn),
    }))
    // reka-ui's positioning leans on ResizeObserver, which jsdom doesn't implement.
    vi.stubGlobal(
      'ResizeObserver',
      class {
        observe() {}
        unobserve() {}
        disconnect() {}
      },
    )
    return () => vi.unstubAllGlobals()
  })

  afterEach(() => {
    wrapper?.unmount()
    wrapper = undefined
  })

  const dialog = () => document.querySelector<HTMLElement>('[role="dialog"]')
  const toggle = () => wrapper!.get<HTMLElement>('button[aria-label="Open full menu"]')
  const settle = async () => {
    await flushPromises()
    // Focus is handed back on a timer.
    await new Promise((resolve) => setTimeout(resolve))
  }

  async function openMenu(startAt = '/', games: Game[] = [MTG]) {
    wrapper = await mountSidebar(games, startAt, document.body)
    toggle().element.focus()
    await toggle().trigger('click')
    await settle()
    expect(dialog()).not.toBeNull()
  }

  async function clickLink(href: string) {
    dialog()!
      .querySelector(`a[href="${href}"]`)!
      .dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, button: 0 }))
    await settle()
  }

  it('opens from a named dialog trigger ahead of the links, and moves focus in', async () => {
    wrapper = await mountSidebar([MTG], '/', document.body)
    expect(wrapper.get('button, a').element).toBe(toggle().element)
    expect(toggle().attributes()).toMatchObject({
      'aria-haspopup': 'dialog',
      'aria-expanded': 'false',
    })
    await toggle().trigger('click')
    await settle()
    expect(toggle().attributes('aria-expanded')).toBe('true')
    expect(toggle().attributes('aria-controls')).toBe(dialog()!.id)
    expect(dialog()!.contains(document.activeElement)).toBe(true)
  })

  for (const games of [[MTG], [MTG, PKM], []]) {
    it(`lists the sidebar's own links, marked the same (${games.length} games)`, async () => {
      await openMenu('/cards/mtg/cards/abc', games)
      const rows = (root: ParentNode) =>
        [...root.querySelectorAll('a')].map((a) => [
          a.getAttribute('href'),
          a.textContent!.trim(),
          a.getAttribute('aria-current'),
        ])
      expect(rows(dialog()!).map(([href]) => href)).toEqual(expectedHrefs(games))
      expect(rows(dialog()!)).toEqual(rows(wrapper!.element.parentElement!.querySelector('nav')!))
    })
  }

  it('shares no landmark name or id with the rail behind it', async () => {
    await openMenu('/', [MTG, PKM])
    const names = [...document.querySelectorAll('nav')].map((nav) => nav.getAttribute('aria-label'))
    expect(names).toHaveLength(2)
    expect(new Set(names).size).toBe(2)
    const ids = [...document.querySelectorAll('[id]')].map((el) => el.id)
    expect(new Set(ids).size).toBe(ids.length)
  })

  it('closes on a chosen link, the current page included', async () => {
    await openMenu('/cards/mtg')
    await clickLink('/cards/mtg')
    expect(dialog()).toBeNull()

    await toggle().trigger('click')
    await settle()
    await clickLink('/sealed/mtg')
    expect(dialog()).toBeNull()
    expect(current(wrapper!)).toEqual([['/sealed/mtg', 'page']])
  })

  it('closes on a navigation from elsewhere', async () => {
    await openMenu()
    await wrapper!.vm.$router.push('/scan')
    await settle()
    expect(dialog()).toBeNull()
  })

  it('closes on Escape or its close button, handing focus back to the toggle', async () => {
    await openMenu()
    document.activeElement!.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }),
    )
    await settle()
    expect(dialog()).toBeNull()
    expect(document.activeElement).toBe(toggle().element)

    await toggle().trigger('click')
    await settle()
    const close = dialog()!.querySelectorAll('button')
    expect([...close].map((button) => button.textContent!.trim())).toEqual(['Close menu'])
    close[0]!.click()
    await settle()
    expect(dialog()).toBeNull()
    expect(document.activeElement).toBe(toggle().element)
  })

  it("closes when the viewport leaves the rail's widths", async () => {
    await openMenu()
    for (const listener of media.listeners) listener({ matches: false })
    await settle()
    expect(dialog()).toBeNull()
    wrapper!.unmount()
    wrapper = undefined
    expect(media.listeners.size).toBe(0)
  })
})
