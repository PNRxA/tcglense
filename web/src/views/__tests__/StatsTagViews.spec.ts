import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { enableAutoUnmount, flushPromises, mount } from '@vue/test-utils'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { createMemoryHistory, createRouter, type Router } from 'vue-router'
import { createPinia } from 'pinia'
import { toValue } from 'vue'
import type { AlmanacFunctionTags, AlmanacMethod, Page, TagEntry } from '@/lib/api'

// The function-tags page and the tag browser, over a real query client and router with the
// fetchers mocked at the `@/lib/api` seam — so the URL state, the paging and the 404 path are
// the real ones.
const api = vi.hoisted(() => ({
  getAlmanacFunctionTags: vi.fn<typeof import('@/lib/api').getAlmanacFunctionTags>(),
  browseTags: vi.fn<typeof import('@/lib/api').browseTags>(),
}))
vi.mock('@/lib/api', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/api')>()),
  ...api,
  listGames: () =>
    Promise.resolve({
      data: [{ id: 'mtg', name: 'Magic: The Gathering', publisher: 'Wizards of the Coast' }],
    }),
}))
vi.mock('@/lib/seo', () => ({ usePageMeta: vi.fn<() => void>() }))

import { ApiError } from '@/lib/api'
import { usePageMeta } from '@/lib/seo'
import StatsFunctionTagsView from '@/views/StatsFunctionTagsView.vue'
import StatsTagsView from '@/views/StatsTagsView.vue'

enableAutoUnmount(afterEach)

const method: AlmanacMethod = {
  as_of: '2026-12-16',
  excluded_layouts: [],
  excluded_set_types: [],
  design_excluded_set_types: ['funny'],
  excluded: {
    folded_variants: 0,
    digital: 0,
    non_english: 0,
    layout: 0,
    set_type: 0,
    undated: 0,
    future: 0,
  },
  printings: 10,
  cards: 10,
}

const functionTags: AlmanacFunctionTags = {
  method,
  available: true,
  total_tags: 4612,
  cards: 100,
  tagged_cards: 80,
  top: Array.from({ length: 20 }, (_, i) => ({
    slug: `tag-${i}`,
    label: `tag ${i}`,
    description: i === 0 ? 'The first tag' : null,
    cards: 50 - i,
    share: (50 - i) / 100,
  })),
  partial_year: 2026,
  years: [
    { year: 2024, cards: 60 },
    { year: 2026, cards: 40 },
  ],
  rarities: [{ key: 'common', cards: 50 }],
  types: [{ key: 'Creature', cards: 40 }],
  trends: ['removal', 'ramp'].map((slug) => ({
    slug,
    label: slug,
    cards: 10,
    by_year: [
      { year: 2024, cards: 6, share: 0.1 },
      { year: 2026, cards: 4, share: 0.1 },
    ],
    by_rarity: [{ key: 'common', cards: 5, share: 0.1 }],
    by_type: [{ key: 'Creature', cards: 4, share: 0.1 }],
  })),
}

function tagPage(total: number, page = 1): Page<TagEntry> {
  return {
    data: Array.from({ length: Math.min(3, total) }, (_, i) => ({
      slug: `slug-${page}-${i}`,
      label: `Label ${page}-${i}`,
      count: i === 0 ? 1 : 1200,
      description: i === 0 ? 'Described' : null,
    })),
    page,
    page_size: 60,
    total,
    has_more: page * 60 < total,
  }
}

let router: Router
async function mountAt(url: string) {
  const Stub = { template: '<div />' }
  router = createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/stats/:game/function-tags', component: StatsFunctionTagsView, props: true },
      {
        path: '/stats/:game/tags/function',
        component: StatsTagsView,
        props: (r) => ({ game: r.params.game, kind: 'function' }),
      },
      {
        path: '/stats/:game/tags/art',
        component: StatsTagsView,
        props: (r) => ({ game: r.params.game, kind: 'art' }),
      },
      { path: '/:any(.*)*', component: Stub },
    ],
  })
  await router.push(url)
  await router.isReady()
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const wrapper = mount(
    { template: '<RouterView />' },
    {
      global: { plugins: [router, createPinia(), [VueQueryPlugin, { queryClient }]] },
    },
  )
  await flushPromises()
  return wrapper
}

const lastMeta = () => vi.mocked(usePageMeta).mock.lastCall![0]!

beforeEach(() => {
  api.getAlmanacFunctionTags.mockResolvedValue(functionTags)
  api.browseTags.mockImplementation((_kind, _game, params) =>
    Promise.resolve(tagPage(150, params.page)),
  )
})

describe('StatsFunctionTagsView', () => {
  it('heads with the vocabulary, ranks the top tags and links each to its search', async () => {
    const wrapper = await mountAt('/stats/mtg/function-tags')
    expect(wrapper.find('[data-test="tags-headline"]').text()).toBe(
      '4,612 function tags · 80% of cards carry at least one',
    )
    const rows = wrapper.findAll('li[data-tag]')
    expect(rows).toHaveLength(15)
    expect(rows[0]!.find('a').attributes('href')).toBe('/cards/mtg/cards?q=otag:tag-0')
    expect(rows[0]!.text()).toContain('The first tag')
    await wrapper.find('button[aria-expanded]').trigger('click')
    expect(wrapper.findAll('li[data-tag]')).toHaveLength(20)
    expect(wrapper.find('[data-test="view-all-tags"]').attributes('href')).toBe(
      '/stats/mtg/tags/function',
    )
    // The reciprocal link to the curated colour pie.
    expect(wrapper.find('a[href="/stats/mtg/color-pie"]').exists()).toBe(true)
    expect(wrapper.find('[data-chart="tag-trends"]').text()).toContain('2026 so far')
    expect(wrapper.find('[data-grid="rarity"] tr[data-row="removal"]').text()).toContain('10%')
    expect(wrapper.find('[data-grid="type"]').text()).toContain('an artifact creature')
    expect(toValue(lastMeta().canonicalPath)).toBe('/stats/mtg/function-tags')
  })

  it('counts a one-card tag as "1 card", never "1 cards"', async () => {
    api.getAlmanacFunctionTags.mockResolvedValue({
      ...functionTags,
      top: [{ slug: 'lone', label: 'lone', description: null, cards: 1, share: 0.01 }],
    })
    const wrapper = await mountAt('/stats/mtg/function-tags')
    const row = wrapper.find('li[data-tag="lone"]')
    expect(row.text()).toContain('1 card')
    expect(row.text()).not.toContain('1 cards')
  })

  it('caps the trend lines at the chart colours, keeping one on', async () => {
    const wrapper = await mountAt('/stats/mtg/function-tags')
    const chips = wrapper.findAll('[aria-label="Tags to chart"] button')
    expect(chips.map((c) => c.attributes('aria-pressed'))).toEqual(['true', 'true'])
    await chips[0]!.trigger('click')
    await chips[1]!.trigger('click')
    expect(chips.map((c) => c.attributes('aria-pressed'))).toEqual(['false', 'true'])
  })

  it('says the tags are missing rather than ranking nothing', async () => {
    api.getAlmanacFunctionTags.mockResolvedValue({
      ...functionTags,
      available: false,
      top: [],
      trends: [],
    })
    const wrapper = await mountAt('/stats/mtg/function-tags')
    expect(wrapper.find('[data-test="tags-unavailable"]').exists()).toBe(true)
    expect(wrapper.find('li[data-tag]').exists()).toBe(false)
  })

  it('treats a 404 as an unknown game', async () => {
    api.getAlmanacFunctionTags.mockRejectedValue(new ApiError('nope', 404))
    const wrapper = await mountAt('/stats/zzz/function-tags')
    expect(wrapper.text()).toContain('no game called “zzz”')
    expect(toValue(lastMeta().noindex)).toBe(true)
  })
})

describe('StatsTagsView', () => {
  it('reads one sorted page and links each tag to its cards', async () => {
    const wrapper = await mountAt('/stats/mtg/tags/function')
    expect(api.browseTags).toHaveBeenLastCalledWith(
      'oracle',
      'mtg',
      { sort: 'count', dir: 'desc', page: 1, pageSize: 60 },
      expect.anything(),
    )
    expect(wrapper.find('h1').text()).toBe('Browse function tags')
    expect(wrapper.find('[data-test="tags-total"]').text()).toBe('150 function tags')
    const row = wrapper.find('li[data-tag="slug-1-0"]')
    expect(row.find('a').attributes('href')).toBe('/cards/mtg/cards?q=otag:slug-1-0')
    expect(row.text()).toContain('1 card')
    expect(wrapper.find('li[data-tag="slug-1-1"]').text()).toContain('1,200 cards')
    expect(wrapper.find('a[rel="next"]').attributes('href')).toBe('/stats/mtg/tags/function?page=2')
    expect(toValue(lastMeta().canonicalPath)).toBe('/stats/mtg/tags/function')
  })

  it('reads the art vocabulary with its own unit and the URL’s sort, search and page', async () => {
    const wrapper = await mountAt('/stats/mtg/tags/art?sort=name-asc&q=sq&page=2')
    expect(api.browseTags).toHaveBeenLastCalledWith(
      'art',
      'mtg',
      { sort: 'name', dir: 'asc', page: 2, pageSize: 60, q: 'sq' },
      expect.anything(),
    )
    expect(wrapper.find('h1').text()).toBe('Browse art tags')
    expect(wrapper.find('li[data-tag="slug-2-1"]').text()).toContain('1,200 artworks')
    expect(wrapper.find('li[data-tag="slug-2-0"] a').attributes('href')).toBe(
      '/cards/mtg/cards?q=art:slug-2-0',
    )
    // The kind switch is a real link that keeps the search and sort and restarts paging.
    const fn = wrapper.find('nav[aria-label="Tag vocabulary"] a[href^="/stats/mtg/tags/function"]')
    expect(fn.attributes('href')).toBe('/stats/mtg/tags/function?sort=name-asc&q=sq')
    expect(wrapper.find('nav[aria-label="Tag vocabulary"] a[aria-current="page"]').text()).toBe(
      'Art tags',
    )
  })

  it('commits a debounced search into the URL and restarts paging', async () => {
    vi.useFakeTimers()
    try {
      const wrapper = await mountAt('/stats/mtg/tags/function?page=2')
      await wrapper.find('input').setValue('ramp')
      vi.advanceTimersByTime(350)
      await flushPromises()
      expect(router.currentRoute.value.query).toEqual({ q: 'ramp' })
      expect(api.browseTags).toHaveBeenLastCalledWith(
        'oracle',
        'mtg',
        { sort: 'count', dir: 'desc', page: 1, pageSize: 60, q: 'ramp' },
        expect.anything(),
      )
    } finally {
      vi.useRealTimers()
    }
  })

  it('tells an empty search from a vocabulary never imported', async () => {
    api.browseTags.mockResolvedValue(tagPage(0))
    const searched = await mountAt('/stats/mtg/tags/function?q=zzz')
    expect(searched.find('[data-test="tags-no-match"]').text()).toContain(
      'No function tags match “zzz”',
    )
    const bare = await mountAt('/stats/mtg/tags/art')
    expect(bare.find('[data-test="tags-not-imported"]').text()).toContain(
      "Art tags haven't been imported",
    )
  })

  it('never claims the vocabulary is missing while clearing a search that matched nothing', async () => {
    let release!: () => void
    api.browseTags.mockImplementation((_kind, _game, params) =>
      params.q
        ? Promise.resolve(tagPage(0))
        : new Promise((resolve) => {
            release = () => resolve(tagPage(150))
          }),
    )
    vi.useFakeTimers()
    try {
      const wrapper = await mountAt('/stats/mtg/tags/function?q=zzzz')
      expect(wrapper.find('[data-test="tags-no-match"]').exists()).toBe(true)
      await wrapper.find('input').setValue('')
      vi.advanceTimersByTime(350)
      await flushPromises()
      // The unfiltered page is still loading: the held zero-match page shows neither empty state.
      expect(router.currentRoute.value.query).toEqual({})
      expect(wrapper.find('[data-test="tags-not-imported"]').exists()).toBe(false)
      expect(wrapper.find('[data-test="tags-no-match"]').exists()).toBe(false)
      expect(wrapper.text()).toContain('Loading function tags')
      release()
      await flushPromises()
      expect(wrapper.find('[data-test="tags-total"]').text()).toBe('150 function tags')
    } finally {
      vi.useRealTimers()
    }
  })

  it('treats a 404 as an unknown game', async () => {
    api.browseTags.mockRejectedValue(new ApiError('nope', 404))
    const wrapper = await mountAt('/stats/zzz/tags/function')
    expect(wrapper.text()).toContain('no game called “zzz”')
    expect(toValue(lastMeta().noindex)).toBe(true)
  })
})
