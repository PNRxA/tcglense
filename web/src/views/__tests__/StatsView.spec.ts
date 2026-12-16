import { afterEach, describe, expect, it, vi } from 'vitest'
import { enableAutoUnmount, flushPromises, mount } from '@vue/test-utils'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { createMemoryHistory, createRouter } from 'vue-router'
import { createPinia } from 'pinia'
import { toValue, type Component } from 'vue'

// The catalog-stats landing and a stats page's shared heading, mounted over a real query
// client and router with the games registry mocked at the `@/lib/api` seam — so the game name,
// the unknown-game soft 404 and the registry-driven tiles are the real ones.
vi.mock('@/lib/api', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/api')>()),
  listGames: () =>
    Promise.resolve({
      data: [{ id: 'mtg', name: 'Magic: The Gathering', publisher: 'Wizards of the Coast' }],
    }),
}))
vi.mock('@/lib/seo', () => ({ usePageMeta: vi.fn<() => void>() }))

import { usePageMeta } from '@/lib/seo'
import { STATS_PAGES } from '@/lib/statsPages'
import StatsRecordsView from '@/views/StatsRecordsView.vue'
import StatsView from '@/views/StatsView.vue'

enableAutoUnmount(afterEach)

const Stub = { template: '<div />' }

async function mountAt(view: Component, game: string) {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/stats', component: Stub },
      { path: '/stats/:game', component: Stub },
      { path: '/stats/:game/:page', component: Stub },
    ],
  })
  await router.push(`/stats/${game}`)
  await router.isReady()
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const wrapper = mount(view, {
    props: { game },
    global: { plugins: [router, createPinia(), [VueQueryPlugin, { queryClient }]] },
  })
  await flushPromises()
  return wrapper
}

const lastMeta = () => vi.mocked(usePageMeta).mock.lastCall![0]!

describe('StatsView', () => {
  it('renders a tile per registry page, linked under the game', async () => {
    const wrapper = await mountAt(StatsView, 'mtg')
    expect(wrapper.find('h1').text()).toBe('Magic: The Gathering statistics')
    const tiles = wrapper.findAll('a[data-stats-page]')
    expect(
      tiles.map((tile) => [tile.attributes('data-stats-page'), tile.attributes('href')]),
    ).toEqual(STATS_PAGES.map((page) => [page.key, `/stats/mtg/${page.key}`]))
    expect(tiles[2]!.text()).toContain('Colour pie in practice')
    // The trail back to the all-games hub.
    expect(wrapper.find('nav[aria-label="Breadcrumb"] a').attributes('href')).toBe('/stats')
  })

  it('indexes a known game, canonical to its landing', async () => {
    await mountAt(StatsView, 'mtg')
    expect(toValue(lastMeta().title)).toBe('Magic: The Gathering statistics')
    expect(toValue(lastMeta().noindex)).toBe(false)
    expect(toValue(lastMeta().canonicalPath)).toBe('/stats/mtg')
  })

  it('keeps a game the catalog lacks out of the index and offers no tiles', async () => {
    const wrapper = await mountAt(StatsView, 'nope')
    expect(wrapper.findAll('a[data-stats-page]')).toHaveLength(0)
    expect(wrapper.text()).toContain("There's no game called “nope”")
    expect(toValue(lastMeta().noindex)).toBe(true)
    expect(toValue(lastMeta().canonicalPath)).toBeNull()
  })
})

describe('a stats page', () => {
  it('heads with its registry wording and a trail back to the game landing', async () => {
    const wrapper = await mountAt(StatsRecordsView, 'mtg')
    expect(wrapper.find('h1').text()).toBe('Records')
    const crumbs = wrapper.findAll('nav[aria-label="Breadcrumb"] a')
    expect(crumbs.map((a) => [a.text(), a.attributes('href')])).toEqual([
      ['Statistics', '/stats'],
      ['Magic: The Gathering', '/stats/mtg'],
    ])
    expect(toValue(lastMeta().canonicalPath)).toBe('/stats/mtg/records')
    expect(toValue(lastMeta().noindex)).toBe(false)
  })
})
