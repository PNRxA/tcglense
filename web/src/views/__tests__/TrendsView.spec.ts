import { beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount } from '@vue/test-utils'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { createPinia } from 'pinia'
import { createMemoryHistory, createRouter } from 'vue-router'
import type { Card, MarketTrends, Product, TrendStats } from '@/lib/api'
import TrendsView from '../TrendsView.vue'

const h = vi.hoisted(() => ({
  calls: [] as { game: string; window: string; minPrice: number }[],
  respond: (() => undefined) as (window: string) => unknown,
}))
vi.mock('@/lib/api', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/api')>()
  return {
    ...actual,
    getMarketTrends: (game: string, window: string, minPrice: number) => {
      h.calls.push({ game, window, minPrice })
      return Promise.resolve(h.respond(window))
    },
    listGames: () => Promise.resolve({ data: [{ id: 'mtg', name: 'Magic' }] }),
    listSets: () => Promise.resolve({ data: [] }),
  }
})

function stats(overrides: Partial<TrendStats> = {}): TrendStats {
  return {
    priced: 4,
    up: 2,
    down: 1,
    unchanged: 1,
    total_prev: '10.00',
    total_now: '11.00',
    change_usd: '1.00',
    change_pct: 10,
    ...overrides,
  }
}
const card = (id: string, name: string) => ({ id, name }) as Card
const mover = (id: string, name: string, change: string) => ({
  card: card(id, name),
  foil: false,
  price_prev: '1.00',
  price_now: '2.00',
  change_usd: change,
  change_pct: 100,
})

function trends(window: string): MarketTrends {
  const empty = window === 'year'
  return {
    window,
    min_price_usd: '1.00',
    singles: {
      latest: '2026-12-15',
      as_of: '2026-12-15',
      baseline: empty ? null : '2026-12-08',
      gainers: empty ? [] : [mover('c1', 'Dollar Gainer', '5.00')],
      losers: empty ? [] : [mover('c2', 'Dollar Loser', '-5.00')],
      pct_gainers: empty ? [] : [mover('c3', 'Percent Gainer', '1.00')],
      pct_losers: [],
      market: stats(),
      by_rarity: empty ? [] : [{ key: 'rare', stats: stats() }],
      by_price_tier: empty ? [] : [{ key: 'under_1', stats: stats() }],
      sets_up: empty
        ? []
        : [{ code: 'dmb', name: 'Dummy Set', set_type: null, released_at: null, stats: stats() }],
      sets_down: [],
      set_min_priced: 20,
    },
    sealed: {
      latest: '2026-12-15',
      as_of: '2026-12-15',
      baseline: empty ? null : '2026-12-08',
      gainers: empty
        ? []
        : [
            {
              product: { id: 'p1', name: 'Sealed Gainer' } as Product,
              foil: false,
              price_prev: '1.00',
              price_now: '2.00',
              change_usd: '1.00',
              change_pct: 100,
            },
          ],
      losers: [],
      pct_gainers: [],
      pct_losers: [],
      market: stats({ priced: 2 }),
    },
  }
}

const MoverRowStub = {
  name: 'MoverRow',
  props: ['mover'],
  template: '<p>{{ mover.card?.name ?? mover.product?.name }}</p>',
}

async function mountAt(url: string) {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/trends/:game', component: TrendsView, props: true },
      { path: '/trends', component: { template: '<div />' } },
      { path: '/cards/:game/sets/:code', component: { template: '<div />' } },
    ],
  })
  await router.push(url)
  await router.isReady()
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const wrapper = mount(TrendsView, {
    props: { game: 'mtg' },
    global: {
      plugins: [router, createPinia(), [VueQueryPlugin, { queryClient }]],
      stubs: { MoverRow: MoverRowStub, SetIcon: true },
    },
  })
  await flushPromises()
  return { router, wrapper }
}

beforeEach(() => {
  h.calls = []
  h.respond = trends
})

describe('TrendsView', () => {
  it('renders the singles page for the default window', async () => {
    const { wrapper } = await mountAt('/trends/mtg')
    expect(h.calls).toEqual([{ game: 'mtg', window: 'week', minPrice: 1 }])
    const text = wrapper.text()
    expect(text).toContain('compared with')
    expect(text).toContain('Dollar Gainer')
    expect(text).toContain('Dollar Loser')
    expect(text).not.toContain('Percent Gainer')
    expect(text).toContain('By rarity')
    expect(text).toContain('By price tier')
    expect(text).toContain('Dummy Set')
    expect(text).toContain('at least 20 priced printings')
  })

  it('moves the window through the URL and refetches', async () => {
    const { router, wrapper } = await mountAt('/trends/mtg')
    const btn = wrapper
      .findAll('[aria-label="Trend window"] button')
      .find((b) => b.text() === '30D')
    await btn!.trigger('click')
    await flushPromises()
    expect(router.currentRoute.value.query).toEqual({ window: 'month' })
    expect(h.calls[h.calls.length - 1]).toEqual({ game: 'mtg', window: 'month', minPrice: 1 })
    // All time is not a market-trends window.
    expect(
      wrapper.findAll('[aria-label="Trend window"] button').map((b) => b.text()),
    ).not.toContain('All')
  })

  it('switches to the percent lists client-side, and the floor refetches', async () => {
    const { router, wrapper } = await mountAt('/trends/mtg')
    await wrapper
      .findAll('button')
      .find((b) => b.text() === '% change')!
      .trigger('click')
    await flushPromises()
    expect(router.currentRoute.value.query).toEqual({ rank: 'pct' })
    expect(h.calls).toHaveLength(1)
    expect(wrapper.text()).toContain('Percent Gainer')
    expect(wrapper.text()).not.toContain('Dollar Gainer')
    await wrapper
      .findAll('button')
      .find((b) => b.text() === '$20+')!
      .trigger('click')
    await flushPromises()
    expect(router.currentRoute.value.query).toEqual({ rank: 'pct', min: '20' })
    expect(h.calls[h.calls.length - 1]).toEqual({ game: 'mtg', window: 'week', minPrice: 20 })
  })

  it('shows sealed movers without the singles-only breakdowns', async () => {
    const { wrapper } = await mountAt('/trends/mtg?kind=sealed')
    expect(wrapper.text()).toContain('Sealed Gainer')
    expect(wrapper.text()).not.toContain('By rarity')
    expect(wrapper.text()).not.toContain('Sets on the move')
    expect(wrapper.text()).toContain('Products priced on both dates')
  })

  it('renders the empty state when the history does not reach the window', async () => {
    const { router, wrapper } = await mountAt('/trends/mtg?window=year')
    expect(wrapper.text()).toContain('Not enough price history for this window yet.')
    expect(wrapper.text()).not.toContain('Biggest movers')
    await wrapper
      .findAll('button')
      .find((b) => b.text() === 'Show the last 7 days')!
      .trigger('click')
    await flushPromises()
    expect(router.currentRoute.value.query).toEqual({})
    expect(wrapper.text()).toContain('Biggest movers')
  })

  it('shows an error state when the read fails', async () => {
    h.respond = () => {
      throw new Error('boom')
    }
    const { wrapper } = await mountAt('/trends/mtg')
    expect(wrapper.text()).toContain("Couldn't load market trends")
  })
})
