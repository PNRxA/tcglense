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
  state.summary = CARDS as CollectionSummary
  state.products = PRODUCTS
  state.sets = [HELD]
  state.failed = false
})

async function render(
  path = '/collection/mtg',
  surface: Partial<HoldingLandingSurface> = {},
  withChart = false,
  change: { changeWindow?: MoverWindow; valueChange?: CollectionValueChange } = {},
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
    await wrapper
      .findAll('button')
      .find((item) => item.text().startsWith('Where the value is'))!
      .trigger('click')
    expect(state.breakdownEnabled?.value).toBe(true)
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
    expect(button(wrapper, 'Sealed products')).toBeUndefined()
    expect(wrapper.find('[aria-label="Change bulk threshold"]').exists()).toBe(false)
    expect(wrapper.text()).toContain('Bulk value')
    expect(hrefs(wrapper)).toContain('/u/alice-0001/mtg/cards')
    // Another owner's landing reuses the component; every link follows the handle.
    handle.value = 'bob-0002'
    await flushPromises()
    expect(hrefs(wrapper).filter((href) => href?.includes('alice'))).toEqual([])
  })
})
