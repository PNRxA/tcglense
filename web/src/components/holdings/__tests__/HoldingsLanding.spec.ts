import { beforeEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h, ref, type Ref } from 'vue'
import { flushPromises, mount } from '@vue/test-utils'
import { createMemoryHistory, createRouter } from 'vue-router'
import { useHoldingsLanding, type HoldingLandingSurface } from '@/composables/useHoldingsLanding'
import type {
  CollectionSet,
  CollectionSummary,
  CollectionValueChange,
  MoverWindow,
  ProductHoldingSummary,
} from '@/lib/api'
import { makeCardSet } from '@/test/fixtures'
import HoldingsLanding from '../HoldingsLanding.vue'

// The one page all four landings draw, over the real landing engine and controlled queries: what
// shows for a loading, empty, failed, cards-only or sealed-only holder, on each surface.
vi.mock('@/composables/useCatalog', () => ({
  useSetsQuery: () => query({ data: [makeCardSet('aaa'), makeCardSet('zzz')] }),
}))
vi.mock('@/composables/useCurrency', () => ({
  useCurrency: () => ({ formatUsd: (raw: string | null | undefined) => (raw ? `$${raw}` : null) }),
}))

const reads = vi.hoisted(() => ({
  movers: undefined as { value: boolean } | undefined,
  buildable: undefined as { value: boolean } | undefined,
  buildableData: undefined as unknown,
}))
vi.mock('@/composables/useCollection', () => ({
  useCollectionMoversQuery: (_g: unknown, _w: unknown, _m: unknown, opts: never) => {
    reads.movers = (opts as { enabled: { value: boolean } }).enabled
    return query(undefined)
  },
}))
vi.mock('@/composables/useBuildablePrecons', () => ({
  useBuildablePreconsQuery: (_g: unknown, opts: never) => {
    reads.buildable = (opts as { enabled: { value: boolean } }).enabled
    return query(reads.buildableData)
  },
}))

function query<T>(data: T | undefined, over: { isPending?: boolean; isError?: boolean } = {}) {
  return {
    data: ref(data),
    isPending: ref(over.isPending ?? data === undefined),
    isError: ref(over.isError ?? false),
  } as never
}

const NO_CARDS = { unique_cards: 0, total_cards: 0, total_value_usd: null, bulk_value_usd: null }
const CARDS = { unique_cards: 3, total_cards: 4, total_value_usd: '20.00', bulk_value_usd: '1.00' }
const NO_PRODUCTS = { unique_products: 0, total_products: 0, total_value_usd: null }
const PRODUCTS = { unique_products: 2, total_products: 2, total_value_usd: '5.00' }
const HELD = {
  ...makeCardSet('aaa', { name: 'Alpha', card_count: 6 }),
  owned_cards: 3,
  owned_copies: 4,
  owned_value_usd: '20.00',
  owned_bulk_value_usd: '1.00',
} as unknown as CollectionSet

const state: {
  summary: CollectionSummary | undefined
  products: ProductHoldingSummary | undefined
  sets: CollectionSet[]
  failed: boolean
  breakdownEnabled?: Ref<boolean>
} = { summary: undefined, products: undefined, sets: [], failed: false }

beforeEach(() => {
  localStorage.clear()
  reads.buildableData = undefined
  state.summary = CARDS as CollectionSummary
  state.products = PRODUCTS
  state.sets = [HELD]
  state.failed = false
})

async function render(
  path = '/collection/mtg',
  surface: Partial<HoldingLandingSurface> = {},
  withChart = false,
  change: {
    changeWindow?: MoverWindow
    valueChange?: CollectionValueChange
    movers?: boolean
    buildable?: boolean
  } = {},
) {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/:pathMatch(.*)*', component: { template: '<div />' } }],
  })
  await router.push(path)
  const failure = () => (state.failed ? { isPending: false, isError: true } : {})
  const Host = defineComponent({
    props: { game: { type: String, required: true } },
    setup(props) {
      const landing = useHoldingsLanding(props, {
        useSummaryQuery: () => query(state.summary, failure()),
        useProductSummaryQuery: () => query(state.products, failure()),
        useHeldSetsQuery: () => query({ data: state.sets }),
        useBreakdownQuery: (_game, opts) => {
          state.breakdownEnabled = opts.enabled
          return query(undefined)
        },
        list: 'collection',
        basePath: '/collection',
        withBulk: true,
        ...surface,
      })
      const open = ref(false)
      return () =>
        h(
          HoldingsLanding,
          {
            landing,
            ...change,
            chartOpen: open.value,
            'onUpdate:chartOpen': (value: boolean) => (open.value = value),
          },
          withChart ? { chart: () => h('div', { 'data-testid': 'chart' }) } : {},
        )
    },
  })
  const wrapper = mount(Host, {
    props: { game: 'mtg' },
    global: {
      plugins: [router],
      stubs: { ProductHoldingSection: { template: '<div data-testid="sealed-sets" />' } },
    },
  })
  return { wrapper, router }
}
type Wrapper = Awaited<ReturnType<typeof render>>['wrapper']
const hrefs = (wrapper: Wrapper) => wrapper.findAll('a').map((link) => link.attributes('href'))
const button = (wrapper: Wrapper, text: string) =>
  wrapper.findAll('button').find((item) => item.text() === text)
const insight = (wrapper: Wrapper, title: string) => wrapper.get(`button[aria-label="${title}"]`)
const insightButtons = (wrapper: Wrapper) =>
  wrapper.findAll('h2 > button[aria-controls]').map((item) => item.attributes('aria-label'))
const ALL = { movers: true, buildable: true }

describe('HoldingsLanding', () => {
  it('leads with cards and sealed products valued together', async () => {
    const { wrapper } = await render()
    expect(wrapper.get('[data-testid="holding-total"]').text()).toBe('$25.00')
    expect(wrapper.text()).toContain('Set progress')
    expect(wrapper.text()).toContain('3 / 6')
    expect(hrefs(wrapper)).toContain('/collection/mtg/cards')
    // The reader's own collection has the threshold cog beside its bulk slice.
    expect(wrapper.find('[aria-label="Change bulk threshold"]').exists()).toBe(true)
  })

  it('shows no figures until both summaries have answered', async () => {
    state.products = undefined
    const { wrapper } = await render()
    expect(wrapper.find('[data-testid="holding-total"]').exists()).toBe(false)
    expect(wrapper.text()).not.toContain('Start your collection')
  })

  it('reads neither the chart nor the breakdown until each is opened', async () => {
    const { wrapper } = await render(undefined, {}, true)
    expect(wrapper.find('[data-testid="chart"]').exists()).toBe(false)
    expect(state.breakdownEnabled?.value).toBe(false)
    await button(wrapper, 'Value over time')!.trigger('click')
    expect(wrapper.find('[data-testid="chart"]').exists()).toBe(true)
    await insight(wrapper, 'Where the value is').trigger('click')
    expect(state.breakdownEnabled?.value).toBe(true)
  })

  it('lays the page out the same whether the chart is open or closed', async () => {
    const { wrapper } = await render(undefined, {}, true)
    const toggle = button(wrapper, 'Value over time')!
    const card = wrapper.get('section[aria-label="Collection value"]')
    const progress = wrapper.get('section[aria-labelledby="set-progress-heading"]')
    // Everything above the chart in the card, and the strip after it.
    const layout = () =>
      [
        card.element.parentElement!,
        card.element,
        ...card.element.firstElementChild!.querySelectorAll('*'),
      ]
        .concat(progress.element, ...progress.element.querySelectorAll('*'))
        .map((el) => el.getAttribute('class'))
    const closed = layout()
    await toggle.trigger('click')
    expect(wrapper.find('[data-testid="chart"]').exists()).toBe(true)
    expect(layout()).toEqual(closed)
    expect(card.element.nextElementSibling).toBe(progress.element)
  })

  it('greets an empty account, and opens the full set list from there', async () => {
    state.summary = NO_CARDS as CollectionSummary
    state.products = NO_PRODUCTS
    state.sets = []
    const { wrapper, router } = await render()
    expect(wrapper.text()).toContain('Start your collection')
    expect(wrapper.find('#holdings-heading').exists()).toBe(false)
    await button(wrapper, 'Browse all sets')!.trigger('click')
    await flushPromises()
    expect(router.currentRoute.value.query.sets).toBe('all')
    expect(wrapper.find('#holdings-heading').exists()).toBe(true)
  })

  it('never calls a failed read an empty account', async () => {
    state.summary = undefined
    state.products = undefined
    state.failed = true
    const { wrapper } = await render()
    expect(wrapper.text()).not.toContain('Start your collection')
    expect(wrapper.find('#holdings-heading').exists()).toBe(true)
  })

  it('switches between cards and sealed products through the URL', async () => {
    const { wrapper, router } = await render()
    await button(wrapper, 'Sealed products')!.trigger('click')
    await flushPromises()
    expect(router.currentRoute.value.query.holdings).toBe('sealed')
    expect(wrapper.find('[data-testid="sealed-sets"]').exists()).toBe(true)
    expect(hrefs(wrapper)).toContain('/collection/mtg/products')
    await button(wrapper, 'Cards')!.trigger('click')
    await flushPromises()
    expect(router.currentRoute.value.query.holdings).toBeUndefined()
  })

  it('opens on the sealed products of somebody who holds only those', async () => {
    state.summary = NO_CARDS as CollectionSummary
    state.sets = []
    const { wrapper, router } = await render()
    expect(wrapper.find('[data-testid="sealed-sets"]').exists()).toBe(true)
    await button(wrapper, 'Cards')!.trigger('click')
    await flushPromises()
    expect(router.currentRoute.value.query.holdings).toBe('cards')
    expect(wrapper.text()).toContain('No sets with collected cards yet.')
  })

  it('leaves an unknown sealed summary to the sealed list, never calling it empty', async () => {
    state.products = undefined
    for (const failed of [false, true]) {
      state.failed = failed
      const { wrapper } = await render('/collection/mtg?holdings=sealed')
      expect(wrapper.find('[data-testid="sealed-sets"]').exists()).toBe(true)
      expect(wrapper.text()).not.toContain('No sealed products')
    }
  })

  it('stays on the cards when a sealed-only holder leaves All sets', async () => {
    state.summary = NO_CARDS as CollectionSummary
    state.sets = []
    const { wrapper, router } = await render('/collection/mtg?sets=all')
    await button(wrapper, 'Collected')!.trigger('click')
    await flushPromises()
    expect(router.currentRoute.value.query).toEqual({ holdings: 'cards' })
    expect(wrapper.text()).toContain('No sets with collected cards yet.')
  })

  it('counts the listed sets at every width', async () => {
    const { wrapper } = await render()
    await wrapper.get('[aria-label="Filter sets by name or code"]').setValue('alp')
    const count = wrapper.findAll('p').find((p) => p.text().includes('matching “alp”'))!
    expect(count.text()).toContain('1 set')
    expect(count.classes()).not.toContain('max-sm:hidden')
  })

  it('keeps the window picker when the chosen window has no change, only where one is read', async () => {
    const none = { change_usd: null, change_pct: null, as_of: null }
    const valueChange = { total: none, cards: none, sealed: none } as CollectionValueChange
    const own = await render(undefined, {}, false, { changeWindow: 'three_year', valueChange })
    expect(own.wrapper.text()).toContain('No change data')
    expect(own.wrapper.find('[aria-label="Change window: 3Y"]').exists()).toBe(true)
    const { wrapper } = await render()
    expect(wrapper.text()).not.toContain('No change data')
    expect(wrapper.find('[aria-label^="Change window"]').exists()).toBe(false)
  })

  it('words the wish list as wants, with no bulk slice', async () => {
    const { wrapper } = await render('/wishlist/mtg', {
      list: 'wishlist',
      basePath: '/wishlist',
      countNoun: 'wanted',
      withBulk: false,
    })
    expect(wrapper.text()).toContain('Total cost')
    expect(wrapper.text()).toContain('Cost by set')
    expect(wrapper.text()).toContain('Wishlisted')
    expect(wrapper.text()).not.toContain('Bulk value')
    expect(hrefs(wrapper)).toContain('/wishlist/mtg/sets/aaa')
    // One insight: a disclosure with its whole title, not a row of short labels.
    expect(insightButtons(wrapper)).toEqual(['Where the cost is'])
    expect(insight(wrapper, 'Where the cost is').text()).toBe('Where the cost is')
  })

  it('keeps a public mirror read-only: held sets only, no cog, its links under the handle', async () => {
    state.products = NO_PRODUCTS
    const handle = ref('alice-0001')
    const { wrapper } = await render('/u/alice-0001/mtg', {
      handle,
      basePath: () => `/u/${handle.value}`,
      useBreakdownQuery: undefined,
    })
    expect(button(wrapper, 'All sets')).toBeUndefined()
    expect(insightButtons(wrapper)).toEqual([])
    expect(wrapper.find('[aria-label="Collection insights"]').exists()).toBe(false)
    expect(button(wrapper, 'Sealed products')).toBeUndefined()
    expect(wrapper.find('[aria-label="Change bulk threshold"]').exists()).toBe(false)
    expect(wrapper.text()).toContain('Bulk value')
    expect(hrefs(wrapper)).toContain('/u/alice-0001/mtg/cards')
    // Another owner's landing reuses the component; every link follows the handle.
    handle.value = 'bob-0002'
    await flushPromises()
    expect(hrefs(wrapper).filter((href) => href?.includes('alice'))).toEqual([])
  })

  it('links every set’s progress from the reader’s own collection, once some are left out', async () => {
    const held = (count: number) =>
      Array.from({ length: count }, (_, i) => ({ ...HELD, code: `s${i}`, name: `Set ${i}` }))
    const link = (wrapper: Wrapper) => wrapper.find('a[aria-label="Show all set progress"]')
    state.sets = held(7)
    const own = (await render()).wrapper
    expect(own.text()).toContain('Top 6 of 7 sets')
    expect(link(own).attributes('href')).toBe('/collection/mtg/set-progress')
    expect(link(own).text()).toBe('Show all')

    const wishlist = await render('/wishlist/mtg', {
      list: 'wishlist',
      basePath: '/wishlist',
      countNoun: 'wanted',
      withBulk: false,
    })
    const mirror = await render('/u/alice-0001/mtg', {
      handle: 'alice-0001',
      basePath: '/u/alice-0001',
    })
    for (const { wrapper } of [wishlist, mirror]) {
      expect(wrapper.text()).toContain('Top 6 of 7 sets')
      expect(link(wrapper).exists()).toBe(false)
    }

    state.sets = held(6)
    const all = (await render()).wrapper
    expect(all.text()).toContain('Set progress')
    expect(link(all).exists()).toBe(false)
  })

  it('opens one insight at a time under a row that never changes', async () => {
    const { wrapper } = await render(undefined, {}, false, ALL)
    const titles = ['Where the value is', 'Biggest movers', 'What can I build?']
    expect(insightButtons(wrapper)).toEqual(titles)
    const row = wrapper.get('[data-testid="insight-row"]')
    // Everything that could size or place the row; only colours and the chevron may differ.
    const shape = () =>
      [row, ...row.findAll('h2, button, span')].map((el) =>
        el.classes().filter((name) => !/(^|:)(text-(muted-)?foreground|bg-\S+)$/.test(name)),
      )
    const closed = shape()
    const open = () =>
      titles.filter((title) => insight(wrapper, title).attributes('aria-expanded') === 'true')
    expect(open()).toEqual([])
    const enabled = () =>
      [state.breakdownEnabled, reads.movers, reads.buildable].map((read) => read?.value)
    expect(enabled()).toEqual([false, false, false])

    for (const [index, title] of titles.entries()) {
      await insight(wrapper, title).trigger('click')
      expect(open()).toEqual([title])
      expect(enabled()).toEqual(titles.map((_, other) => other === index))
      expect(insightButtons(wrapper)).toEqual(titles)
      expect(shape()).toEqual(closed)
      const panel = wrapper.get(`[id="${insight(wrapper, title).attributes('aria-controls')}"]`)
      expect(panel.attributes('hidden')).toBeUndefined()
    }
    await insight(wrapper, titles[2]!).trigger('click')
    expect(open()).toEqual([])
    expect(enabled()).toEqual([false, false, false])
    expect(shape()).toEqual(closed)
  })

  it('remembers the open insight, and closes one the page no longer offers', async () => {
    const first = await render(undefined, {}, false, ALL)
    await insight(first.wrapper, 'Biggest movers').trigger('click')
    const again = await render(undefined, {}, false, ALL)
    expect(insight(again.wrapper, 'Biggest movers').attributes('aria-expanded')).toBe('true')
    expect(reads.movers?.value).toBe(true)
    // Movers hidden in the display settings.
    const hidden = await render(undefined, {}, false, { buildable: true })
    expect(insightButtons(hidden.wrapper)).toEqual(['Where the value is', 'What can I build?'])
    expect(hidden.wrapper.find('h2 > button[aria-expanded="true"]').exists()).toBe(false)
  })

  it('lands with the insight a link names, once', async () => {
    const { wrapper, router } = await render(
      '/collection/mtg?insight=movers&sets=all',
      {},
      false,
      ALL,
    )
    await flushPromises()
    expect(insight(wrapper, 'Biggest movers').attributes('aria-expanded')).toBe('true')
    expect(router.currentRoute.value.query).toEqual({ sets: 'all' })
  })

  it('answers what can be built inline, and links the whole ranking', async () => {
    const row = (slug: string, share: number) => ({
      precon: { slug, name: slug, color_identity: null, card_count: 100, deck_type: 'Commander' },
      share,
      missing_count: 12,
      nonbasic_missing_count: 12,
      missing_cheapest_usd: '41.20',
      missing_unpriced_cards: 1,
    })
    reads.buildableData = { data: [row('near', 0.83), row('none', 0)], total: 2 }
    const { wrapper } = await render(undefined, {}, false, ALL)
    await insight(wrapper, 'What can I build?').trigger('click')
    expect(wrapper.text()).toContain('83% · 12 cards to go')
    expect(wrapper.text()).toContain('at least $41.20 to finish')
    expect(hrefs(wrapper)).toContain('/decks/mtg/precons/near')
    // Nothing of it is owned, so it isn't an answer.
    expect(hrefs(wrapper)).not.toContain('/decks/mtg/precons/none')
    // The page that reads `?sort=`; the precon landing ignores it.
    expect(hrefs(wrapper)).toContain('/decks/mtg/precons/all?sort=share')
  })

  it('offers somebody with only sealed products their movers alone', async () => {
    state.summary = NO_CARDS as CollectionSummary
    state.sets = []
    const { wrapper } = await render(undefined, {}, false, ALL)
    expect(insightButtons(wrapper)).toEqual(['Biggest movers'])
  })
})
