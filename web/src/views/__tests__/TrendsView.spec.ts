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
      total: { as_of: '2026-12-15', priced: 9, total_usd: '25.00' },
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
      total: { as_of: '2026-12-15', priced: 3, total_usd: '180.00' },
    },
  }
}

// A long list per side — more than the collapsed five — for the "Show more" control.
const many = (prefix: string, n: number, sign: '' | '-') =>
  Array.from({ length: n }, (_, i) => mover(`${prefix}${i}`, `${prefix} ${i + 1}`, `${sign}1.00`))
function longTrends(window: string): MarketTrends {
  const data = trends(window)
  data.singles.gainers = many('Gainer', 8, '')
  data.singles.losers = many('Loser', 3, '-')
  data.singles.pct_gainers = many('PctGainer', 7, '')
  return data
}

/** A response the test settles by hand, to look at the page while a read is in flight. */
function deferred<T>() {
  let resolve!: (value: T) => void
  const promise = new Promise<T>((r) => (resolve = r))
  return { promise, resolve }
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

const moverNames = (wrapper: Awaited<ReturnType<typeof mountAt>>['wrapper'], prefix: string) =>
  wrapper
    .findAll('li p')
    .map((p) => p.text())
    .filter((name) => name.startsWith(`${prefix} `))
const toggle = (wrapper: Awaited<ReturnType<typeof mountAt>>['wrapper']) =>
  wrapper.find('button[aria-expanded]')
async function pickWindow(wrapper: Awaited<ReturnType<typeof mountAt>>['wrapper'], label: string) {
  const btn = wrapper.findAll('[aria-label="Trend window"] button').find((b) => b.text() === label)
  await btn!.trigger('click')
  await flushPromises()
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
    // The window-independent total beside the window's compared value, and why they differ.
    expect(text).toContain('Total market value')
    expect(text).toContain('$25.00')
    expect(text).toContain('9 printings priced on')
    expect(text).toContain('Compared value')
    expect(text).toContain('$11.00')
    expect(text).toContain('Compared value covers 4 of the 9 priced printings')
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
    expect(wrapper.text()).toContain('3 products priced on')
    expect(wrapper.text()).toContain('Compared value covers 2 of the 3 priced products')
  })

  it('renders the empty state when the history does not reach the window', async () => {
    const { router, wrapper } = await mountAt('/trends/mtg?window=year')
    expect(wrapper.text()).toContain('Not enough price history for this window yet.')
    expect(wrapper.text()).not.toContain('Biggest movers')
    // The total doesn't depend on the window, so it still shows; the compared tile says why
    // it has nothing.
    expect(wrapper.text()).toContain('$25.00')
    expect(wrapper.text()).toContain("doesn't reach back this far yet, so nothing is compared")
    expect(wrapper.text()).not.toContain('Breadth')
    await wrapper
      .findAll('button')
      .find((b) => b.text() === 'Show the last 7 days')!
      .trigger('click')
    await flushPromises()
    expect(router.currentRoute.value.query).toEqual({})
    expect(wrapper.text()).toContain('Biggest movers')
  })

  it('degrades to the compared-only view for a body cached before `total` existed', async () => {
    h.respond = (window) => {
      const data = trends(window) as unknown as Record<string, Record<string, unknown>>
      delete data.singles!.total
      delete data.sealed!.total
      return data
    }
    const { wrapper } = await mountAt('/trends/mtg')
    const text = wrapper.text()
    expect(text).not.toContain('Total market value')
    expect(text).toContain('Compared value')
    expect(text).toContain('Compared value covers 4 printings')
    expect(text).toContain('Dollar Gainer')
  })

  it('shows an error state when the read fails', async () => {
    h.respond = () => {
      throw new Error('boom')
    }
    const { wrapper } = await mountAt('/trends/mtg')
    expect(wrapper.text()).toContain("Couldn't load market trends")
  })

  it('labels held figures with the window they answered, not the one loading', async () => {
    const { wrapper } = await mountAt('/trends/mtg')
    expect(wrapper.find('.stat-change').text()).toContain('7D')
    const pending = deferred<MarketTrends>()
    h.respond = () => pending.promise
    await pickWindow(wrapper, '30D')
    // The week's figures are still on screen (dimmed), so they keep the week's label.
    expect(wrapper.find('[aria-busy="true"]').exists()).toBe(true)
    expect(wrapper.text()).toContain('Dollar Gainer')
    const line = wrapper.find('.stat-change').text()
    expect(line).toContain('7D')
    expect(line).not.toContain('30D')
    pending.resolve(trends('month'))
    await flushPromises()
    expect(wrapper.find('[aria-busy="true"]').exists()).toBe(false)
    expect(wrapper.find('.stat-change').text()).toContain('30D')
  })

  it("never shows another game's figures while a new game loads", async () => {
    const { wrapper } = await mountAt('/trends/mtg')
    expect(wrapper.text()).toContain('Dollar Gainer')
    const pending = deferred<MarketTrends>()
    h.respond = () => pending.promise
    await wrapper.setProps({ game: 'other' })
    await flushPromises()
    expect(h.calls[h.calls.length - 1]).toEqual({ game: 'other', window: 'week', minPrice: 1 })
    expect(wrapper.text()).not.toContain('Dollar Gainer')
    expect(wrapper.text()).not.toContain('Biggest movers')
    pending.resolve(trends('week'))
    await flushPromises()
    expect(wrapper.text()).toContain('Dollar Gainer')
  })

  it("never carries a held window's figures on to another game", async () => {
    const { wrapper } = await mountAt('/trends/mtg')
    const pending = deferred<MarketTrends>()
    h.respond = () => pending.promise
    // The week's figures are now a held placeholder while the month loads…
    await pickWindow(wrapper, '30D')
    expect(wrapper.find('[aria-busy="true"]').exists()).toBe(true)
    // …and the game changes before it answers.
    await wrapper.setProps({ game: 'other' })
    await flushPromises()
    expect(wrapper.text()).not.toContain('Dollar Gainer')
    expect(wrapper.text()).not.toContain('Biggest movers')
  })

  it('shows five movers a side until "Show more" expands both, and collapses back', async () => {
    h.respond = longTrends
    const { router, wrapper } = await mountAt('/trends/mtg')
    expect(moverNames(wrapper, 'Gainer')).toHaveLength(5)
    expect(moverNames(wrapper, 'Loser')).toHaveLength(3)
    expect(toggle(wrapper).text()).toBe('Show more')
    expect(toggle(wrapper).attributes('aria-expanded')).toBe('false')
    await toggle(wrapper).trigger('click')
    expect(moverNames(wrapper, 'Gainer')).toHaveLength(8)
    expect(moverNames(wrapper, 'Loser')).toHaveLength(3)
    expect(toggle(wrapper).text()).toBe('Show less')
    expect(toggle(wrapper).attributes('aria-expanded')).toBe('true')
    // Not URL state.
    expect(router.currentRoute.value.query).toEqual({})
    await toggle(wrapper).trigger('click')
    expect(moverNames(wrapper, 'Gainer')).toHaveLength(5)
    expect(toggle(wrapper).attributes('aria-expanded')).toBe('false')
  })

  it('hides "Show more" when neither side has more than five', async () => {
    const { wrapper } = await mountAt('/trends/mtg')
    expect(wrapper.text()).toContain('Dollar Gainer')
    expect(toggle(wrapper).exists()).toBe(false)
    expect(wrapper.text()).not.toContain('Show more')
  })

  it('collapses the movers again when the window or the ranking changes', async () => {
    h.respond = longTrends
    const { wrapper } = await mountAt('/trends/mtg')
    await toggle(wrapper).trigger('click')
    expect(moverNames(wrapper, 'Gainer')).toHaveLength(8)
    await pickWindow(wrapper, '30D')
    expect(moverNames(wrapper, 'Gainer')).toHaveLength(5)
    expect(toggle(wrapper).attributes('aria-expanded')).toBe('false')

    await toggle(wrapper).trigger('click')
    await wrapper
      .findAll('button')
      .find((b) => b.text() === '% change')!
      .trigger('click')
    await flushPromises()
    expect(moverNames(wrapper, 'PctGainer')).toHaveLength(5)
    expect(toggle(wrapper).text()).toBe('Show more')
  })

  it('words the caption without a count, true collapsed or expanded', async () => {
    h.respond = longTrends
    const { wrapper } = await mountAt('/trends/mtg')
    expect(wrapper.text()).toContain('The biggest moves in dollars')
    expect(wrapper.text()).not.toContain('ten biggest')
  })
})
