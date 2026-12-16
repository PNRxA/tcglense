import { beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount } from '@vue/test-utils'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { createPinia } from 'pinia'
import { createMemoryHistory, createRouter } from 'vue-router'
import { ApiError, type Card, type ReprintCard, type ReprintStats } from '@/lib/api'
import ReprintStatsView from '../ReprintStatsView.vue'

const h = vi.hoisted(() => ({
  calls: [] as string[],
  respond: ((_game: string) => Promise.resolve(undefined)) as (game: string) => Promise<unknown>,
}))
vi.mock('@/lib/api', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/api')>()
  return {
    ...actual,
    getReprintStats: (game: string) => {
      h.calls.push(game)
      return h.respond(game)
    },
    listGames: () => Promise.resolve({ data: [{ id: 'mtg', name: 'Magic' }] }),
  }
})

const card = (id: string, name: string, set = 'dmb') =>
  ({ id, name, set_code: set, set_name: 'Dummy', collector_number: '7', has_image: false }) as Card
const entry = (id: string, name: string, over: Partial<ReprintCard> = {}): ReprintCard => ({
  card: card(id, name),
  printings: 4,
  sets: 3,
  first_printed: '1994-04-01',
  last_printed: '2009-03-04',
  priced_printings: 4,
  cheapest_usd: '12.00',
  ...over,
})

function stats(): ReprintStats {
  return {
    most_reprinted: {
      cards: 40,
      reprinted: 30,
      printings: 90,
      top: [entry('m1', 'Lightning Bolt', { printings: 31 })],
    },
    basic_lands: { cards: 6, reprinted: 6, printings: 120, top: [entry('b1', 'Island')] },
    due_for_reprint: {
      min_price_usd: '5.00',
      eligible: 2,
      top: [entry('d1', 'Old Staple')],
    },
    never_reprinted: { min_price_usd: '5.00', eligible: 0, top: [] },
    reserved_list: {
      cards: 3,
      priced: 2,
      unpriced: 1,
      total_usd: '900.00',
      top: [
        entry('r1', 'Ancient Tome', { cheapest_usd: '850.00' }),
        entry('r2', 'Old Relic', { cheapest_usd: '50.00', printings: 1 }),
      ],
    },
    price_gaps: {
      eligible: 1,
      implausible: 2,
      top: [
        {
          low: card('g1', 'Gap Card', 'aaa'),
          high: card('g2', 'Gap Card', 'zzz'),
          low_usd: '1.00',
          high_usd: '41.00',
          gap_usd: '40.00',
          ratio: 41,
          printings: 2,
          priced_printings: 2,
        },
      ],
    },
  }
}

async function mountAt(game: string) {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/stats/:game/reprints', component: ReprintStatsView, props: true },
      { path: '/stats', component: { template: '<div />' } },
      { path: '/stats/:game', component: { template: '<div />' } },
      { path: '/cards/:game/cards/:id', component: { template: '<div />' } },
    ],
  })
  await router.push(`/stats/${game}/reprints`)
  await router.isReady()
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const wrapper = mount(ReprintStatsView, {
    props: { game },
    global: {
      plugins: [router, createPinia(), [VueQueryPlugin, { queryClient }]],
      stubs: { CardImage: true },
    },
  })
  await flushPromises()
  return { router, wrapper }
}

beforeEach(() => {
  h.calls = []
  h.respond = () => Promise.resolve(stats())
})

describe('ReprintStatsView', () => {
  it('renders every section from the payload', async () => {
    const { wrapper } = await mountAt('mtg')
    expect(h.calls).toEqual(['mtg'])
    const text = wrapper.text()
    expect(text).toContain('Reprint watch')
    for (const title of [
      'Most reprinted',
      'Due for a reprint',
      'Never reprinted',
      'The Reserved List',
      'Widest price gaps',
      'Basic lands',
    ]) {
      expect(text).toContain(title)
    }
    expect(text).toContain('Lightning Bolt')
    expect(text).toContain('Old Staple')
    expect(text).toContain('Island')
    // The floor comes from the payload, and an empty list says so.
    expect(text).toContain('from $5.00')
    expect(text).toContain('No single-printing card from $5.00.')
    // The Reserved List total never folds the unpriced card in as $0.
    expect(text).toContain('$900.00')
    expect(text).toContain('1 unpriced, not counted')
    expect(text).toContain('unpriced')
    expect(text).not.toContain('$0.00')
    expect(text).toContain('cheapest printing')
    // Price gaps: both printings, the gap, the ratio and the quiet bad-data count.
    expect(text).toContain('AAA #7')
    expect(text).toContain('ZZZ #7')
    expect(text).toContain('$40.00')
    expect(text).toContain('41×')
    expect(text).toContain('2 cards left out as likely bad price data')
    // Capped lists say how many there are in all.
    expect(text).toContain('The top 1 of 30 reprinted cards')
    // The Reserved List lists priced cards only, so its count line is against `priced`.
    expect(text).toContain('All 2 priced cards')
  })

  it('words the Reserved List empty state by whether it has cards at all', async () => {
    h.respond = () => {
      const s = stats()
      s.basic_lands.top = [entry('b2', 'Wastes', { printings: 1 })]
      s.reserved_list = { cards: 3, priced: 0, unpriced: 3, total_usd: '0.00', top: [] }
      s.price_gaps = { eligible: 0, implausible: 0, top: [] }
      return Promise.resolve(s)
    }
    let { wrapper } = await mountAt('mtg')
    let text = wrapper.text()
    expect(text).toContain('No Reserved List card has a price yet.')
    // No priced card: the tile shows a dash, never a $0.00 total.
    expect(text).not.toContain('$0.00')
    expect(text).toContain('3 unpriced, not counted')
    expect(text).not.toContain('No Reserved List cards in the catalog.')
    expect(text).toContain('No card has two printings priced apart yet.')
    // A one-printing ranked row reads singular.
    const wastes = wrapper.findAll('li').find((li) => li.text().includes('Wastes'))!
    expect(wastes.text()).toContain('printing')
    expect(wastes.text()).not.toContain('printings')

    h.respond = () => {
      const s = stats()
      s.reserved_list = { cards: 0, priced: 0, unpriced: 0, total_usd: '0.00', top: [] }
      return Promise.resolve(s)
    }
    ;({ wrapper } = await mountAt('mtg'))
    text = wrapper.text()
    expect(text).toContain('No Reserved List cards in the catalog.')
    expect(text).not.toContain('has a price yet')
  })

  it('links rows to the card pages and opens the modal on a plain click', async () => {
    const { router, wrapper } = await mountAt('mtg')
    const link = wrapper.findAll('a').find((a) => a.text() === 'Lightning Bolt')!
    expect(link.attributes('href')).toBe('/cards/mtg/cards/m1')
    await link.trigger('click', { button: 0 })
    await flushPromises()
    expect(router.currentRoute.value.query.card).toBe('m1')
    const low = wrapper.findAll('a').find((a) => a.text() === 'AAA #7')!
    expect(low.attributes('href')).toBe('/cards/mtg/cards/g1')
  })

  it('shows the not-found state for an unknown game', async () => {
    h.respond = () => Promise.reject(new ApiError('not found', 404))
    const { wrapper } = await mountAt('nope')
    expect(wrapper.text()).toContain('no game called')
  })
})
