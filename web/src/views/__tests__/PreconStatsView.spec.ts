import { beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount } from '@vue/test-utils'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { createPinia } from 'pinia'
import { createMemoryHistory, createRouter } from 'vue-router'
import { ApiError, type Card, type PreconCatalogStats, type PreconDeck } from '@/lib/api'
import PreconStatsView from '../PreconStatsView.vue'

const h = vi.hoisted(() => ({
  calls: [] as string[],
  respond: (() => Promise.resolve(undefined)) as () => Promise<unknown>,
}))
vi.mock('@/lib/api', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/api')>()
  return {
    ...actual,
    getPreconCatalogStats: (game: string) => {
      h.calls.push(game)
      return h.respond()
    },
    listGames: () => Promise.resolve({ data: [{ id: 'mtg', name: 'Magic' }] }),
  }
})

const card = (id: string, name: string) =>
  ({ id, name, set_code: 'dmb', collector_number: '1', has_image: false }) as Card
const precon = (slug: string, name: string) => ({ slug, name }) as PreconDeck
const deckRef = (slug: string, name: string) => ({
  slug,
  name,
  set_code: 'dmb',
  released_at: '2024-01-15',
})

function identities(): PreconCatalogStats['by_color_identity'] {
  const wubrg = ['W', 'U', 'B', 'R', 'G']
  const subsets: string[][] = []
  for (let mask = 0; mask < 32; mask++) subsets.push(wubrg.filter((_, i) => mask & (1 << i)))
  subsets.sort((a, b) => a.length - b.length)
  return subsets.map((color_identity) => ({
    color_identity,
    count: color_identity.join('') === 'WUB' ? 3 : 0,
  }))
}

function stats(overrides: Partial<PreconCatalogStats> = {}): PreconCatalogStats {
  return {
    deck_count: 5,
    staples: [{ card: card('c1', 'Sol Ring'), decks: 3, share: 0.6, copies: 3 }],
    staple_basis: 5,
    staple_min_decks: 2,
    by_year: [
      {
        year: 2024,
        deck_count: 3,
        by_type: [{ type: 'Commander Deck', count: 3 }],
        priced: 2,
        median_value_usd: '22.00',
      },
      { year: null, deck_count: 2, by_type: [], priced: 0, median_value_usd: null },
    ],
    by_type: [{ type: 'Commander Deck', count: 3 }],
    by_color_identity: identities(),
    color_identity_unknown: 1,
    value: {
      compared: 2,
      above_msrp: 1,
      below_msrp: 1,
      at_msrp: 0,
      no_product: 1,
      shared_product: 1,
      no_msrp: 1,
      unpriced: 0,
      median_ratio: 0.7378,
      top_above: [
        {
          precon: precon('up-deck', 'Up Deck'),
          product_id: '900004',
          product_name: 'Up Deck Product',
          msrp_usd: '19.99',
          value_usd: '25.75',
          difference_usd: '5.76',
          ratio: 1.2881,
        },
      ],
      top_below: [
        {
          precon: precon('down-deck', 'Down Deck'),
          product_id: '900006',
          product_name: 'Down Deck Product',
          msrp_usd: '39.99',
          value_usd: '7.50',
          difference_usd: '-32.49',
          ratio: 0.1875,
        },
      ],
    },
    valuable_cards: [
      {
        card: card('c2', 'Mana Crypt'),
        foil: true,
        price_usd: '150.00',
        precon_count: 5,
        precons: [deckRef('a', 'Deck A'), deckRef('b', 'Deck B'), deckRef('c', 'Deck C')],
      },
    ],
    ...overrides,
  }
}

async function mountAt(game = 'mtg') {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/stats/:game/precons', component: PreconStatsView, props: true },
      { path: '/:rest(.*)*', component: { template: '<div />' } },
    ],
  })
  await router.push(`/stats/${game}/precons`)
  await router.isReady()
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const wrapper = mount(PreconStatsView, {
    props: { game },
    global: {
      plugins: [router, createPinia(), [VueQueryPlugin, { queryClient }]],
      stubs: { CardImage: true },
    },
  })
  await flushPromises()
  return wrapper
}

beforeEach(() => {
  h.calls = []
  h.respond = () => Promise.resolve(stats())
})

describe('PreconStatsView', () => {
  it('renders every section from one read', async () => {
    const wrapper = await mountAt()
    expect(h.calls).toEqual(['mtg'])
    const text = wrapper.text()
    // Summary, staples and their basis.
    expect(text).toContain('Compared to MSRP')
    expect(text).toContain('Sol Ring')
    expect(text).toContain('60%')
    expect(text).toContain('basic lands left out')
    // Years: the undated row is kept; an unknown median is a dash, partial pricing is said.
    expect(text).toContain('Undated')
    expect(text).toContain('$22.00')
    expect(text).toContain('2 of 3 priced')
    expect(wrapper.find('table').exists()).toBe(true)
    // Identities: the gaps are flagged, the unread decks counted apart.
    expect(text).toContain('Most served: Esper (3 decks)')
    expect(text).toContain('31 of 32 identities have no precon yet')
    expect(text).toContain('None yet')
    expect(text).toContain('1 deck has no colour identity to read')
  })

  it('words value as an estimate and says every unknown bucket', async () => {
    const wrapper = await mountAt()
    const text = wrapper.text()
    expect(text).toContain('is an estimate')
    expect(text).toContain('not what the sealed product sells for')
    expect(text).toContain('2 of 5 decks can be compared.')
    expect(text).toContain('1 with no linked sealed product')
    expect(text).toContain('1 sold in a multi-deck product')
    expect(text).toContain('first product listed for it')
    expect(text).toContain('1 with no MSRP on record')
    expect(text).toContain('0 with no priced cards')
    expect(text).toContain('0.74×')
    expect(text).toContain('+$5.76')
    expect(text).toContain('−$32.49')
    expect(wrapper.find('.text-success').exists()).toBe(true)
    expect(wrapper.find('.text-destructive').exists()).toBe(true)
    const links = wrapper.findAll('a').map((a) => a.attributes('href'))
    expect(links).toContain('/decks/mtg/precons/up-deck')
    expect(links).toContain('/sealed/mtg/900006')
  })

  it('lists the valuable cards with a foil chip and the decks beyond the three named', async () => {
    const wrapper = await mountAt()
    const text = wrapper.text()
    expect(text).toContain('Mana Crypt')
    expect(text).toContain('Foil')
    expect(text).toContain('$150.00')
    expect(text).toContain('Deck C')
    expect(text).toContain('+2 more')
    expect(wrapper.find('a[href="/cards/mtg/cards/c2"]').exists()).toBe(true)
  })

  it('hides the comparison figures when no deck can be compared', async () => {
    h.respond = () =>
      Promise.resolve(
        stats({
          value: {
            ...stats().value,
            compared: 0,
            above_msrp: 0,
            below_msrp: 0,
            median_ratio: null,
            top_above: [],
            top_below: [],
            no_product: 3,
            shared_product: 1,
          },
          staples: [],
          valuable_cards: [],
        }),
      )
    const text = (await mountAt()).text()
    expect(text).toContain('0 of 5 decks can be compared.')
    expect(text).not.toContain('Most above MSRP')
    expect(text).toContain('No card appears in 2 decks or more yet.')
    expect(text).toContain('No priced card in any precon yet.')
  })

  it('says when a game has no precons', async () => {
    h.respond = () => Promise.resolve(stats({ deck_count: 0 }))
    expect((await mountAt()).text()).toContain('No preconstructed decks for Magic yet.')
  })

  it('shows a not-found notice for an unknown game', async () => {
    h.respond = () => Promise.reject(new ApiError('not found', 404))
    const wrapper = await mountAt('nope')
    expect(wrapper.text()).toContain("There's no game called “nope” in the catalog.")
    expect(wrapper.find('[data-test="browse-precons"]').exists()).toBe(false)
  })

  it('opens like its sibling stats pages: the stats trail, the registry wording, a way back', async () => {
    const wrapper = await mountAt()
    const crumbs = wrapper.find('nav[aria-label="Breadcrumb"]')
    expect(crumbs.text()).toContain('Statistics')
    expect(crumbs.text()).toContain('Magic')
    expect(crumbs.text()).toContain('Preconstructed decks')
    const crumbLinks = crumbs.findAll('a').map((a) => a.attributes('href'))
    expect(crumbLinks).toEqual(['/stats', '/stats/mtg'])
    expect(wrapper.find('h1').text()).toBe('Preconstructed decks')
    expect(wrapper.find('[data-test="browse-precons"]').attributes('href')).toBe(
      '/decks/mtg/precons',
    )
  })

  it('shows a retry message when the read fails', async () => {
    h.respond = () => Promise.reject(new ApiError('boom', 500))
    expect((await mountAt()).text()).toContain("Couldn't load preconstructed deck stats.")
  })
})
