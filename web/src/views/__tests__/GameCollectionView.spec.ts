import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { createPinia, setActivePinia } from 'pinia'
import { createMemoryHistory, createRouter, RouterView } from 'vue-router'
import { collectionMoversLocation } from '@/lib/holdingInsights'
import { useAuthStore } from '@/stores/auth'
import GameCollectionView from '../GameCollectionView.vue'

// The collection landing over the real landing engine and queries, with the API mocked: what its
// server-kept display settings and a link into its movers do to the insights card.
const api = vi.hoisted(() => {
  const read = () => vi.fn<(...args: unknown[]) => Promise<unknown>>()
  return {
    listGames: read(),
    listSets: read(),
    getCollectionSummary: read(),
    getCollectionProductSummary: read(),
    getCollectionSets: read(),
    getCollectionValueChange: read(),
    getCollectionVisibility: read(),
    getCollectionMovers: read(),
    getCollectionRotation: read(),
  }
})
vi.mock('@/lib/api', async (original) => ({
  ...(await original<typeof import('@/lib/api')>()),
  ...api,
}))

const KEY = 'tcglense_collection_insight'
const calls: string[] = []
let mounted: VueWrapper | undefined

beforeEach(() => {
  localStorage.clear()
  calls.length = 0
  for (const read of Object.values(api)) read.mockReset().mockResolvedValue({ data: [] })
  api.getCollectionSummary.mockResolvedValue({
    unique_cards: 80,
    total_cards: 216,
    total_value_usd: '100.00',
    bulk_value_usd: '5.00',
  })
  api.getCollectionProductSummary.mockResolvedValue({
    unique_products: 0,
    total_products: 0,
    total_value_usd: null,
  })
  api.getCollectionValueChange.mockResolvedValue({ total: null, cards: null, sealed: null })
  api.getCollectionVisibility.mockResolvedValue({ show_value_chart: true, show_movers: true })
  api.getCollectionRotation.mockResolvedValue({ data: null })
  // Never answered: these tests only ask whether it was sent.
  api.getCollectionMovers.mockReturnValue(new Promise(() => {}))
  vi.stubGlobal('scrollTo', () => calls.push('router'))
  Element.prototype.scrollIntoView = () => void calls.push('insights')
})
afterEach(() => {
  mounted?.unmount()
  mounted = undefined
  vi.unstubAllGlobals()
  delete (Element.prototype as Partial<Element>).scrollIntoView
})

async function settle() {
  await flushPromises()
  await new Promise((resolve) => setTimeout(resolve, 5))
  await flushPromises()
}

async function start(path: string) {
  const pinia = createPinia()
  setActivePinia(pinia)
  const auth = useAuthStore()
  auth.$patch({ sessionResolved: true })
  auth.accessToken = 'token'
  auth.user = { id: 1 } as unknown as typeof auth.user
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/collection/:game', component: GameCollectionView, props: true },
      { path: '/:all(.*)*', component: { template: '<div />' } },
    ],
    // The app's own: a new page starts at its top.
    scrollBehavior: (to, from) => (to.path === from.path ? false : { top: 0 }),
  })
  await router.push(path)
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  mounted = mount(RouterView, {
    global: {
      plugins: [pinia, router, [VueQueryPlugin, { queryClient }]],
      stubs: {
        HoldingQuickAdd: true,
        HoldingScanLink: true,
        CollectionImportControls: true,
        CollectionSettingsMenu: true,
        HoldingsSection: true,
        PriceChart: true,
      },
    },
  })
  await settle()
  return { wrapper: mounted, router }
}
const movers = (wrapper: VueWrapper) => wrapper.find('button[aria-label="Biggest movers"]')

describe('GameCollectionView insights', () => {
  it('scrolls a "More movers" arrival to the open movers, after the router’s own scroll', async () => {
    // The first visit leaves both summaries cached, as Home does.
    const { wrapper, router } = await start('/collection/mtg')
    await router.push('/')
    await settle()
    calls.length = 0
    await router.push(collectionMoversLocation('mtg'))
    await settle()
    expect(movers(wrapper).attributes('aria-expanded')).toBe('true')
    expect(router.currentRoute.value.query).toEqual({})
    expect(calls).toEqual(['router', 'insights'])
  })

  it('holds remembered movers until the settings answer, and forgets hidden ones', async () => {
    localStorage.setItem(KEY, 'movers')
    let answer!: (value: object) => void
    api.getCollectionVisibility.mockReturnValue(new Promise((resolve) => (answer = resolve)))
    const { wrapper } = await start('/collection/mtg')
    expect(wrapper.find('[data-testid="insight-row"]').exists()).toBe(false)
    expect(wrapper.text()).not.toContain('single-copy price moves')
    answer({ show_value_chart: true, show_movers: false })
    await settle()
    expect(wrapper.find('[data-testid="insight-row"]').exists()).toBe(true)
    expect(movers(wrapper).exists()).toBe(false)
    expect(api.getCollectionMovers).not.toHaveBeenCalled()
    expect(localStorage.getItem(KEY)).toBe('')
  })

  it('opens remembered movers once the settings show them, or fail to load', async () => {
    for (const fails of [false, true]) {
      localStorage.setItem(KEY, 'movers')
      api.getCollectionMovers.mockClear()
      if (fails) api.getCollectionVisibility.mockRejectedValue(new Error('down'))
      const { wrapper } = await start('/collection/mtg')
      expect(movers(wrapper).attributes('aria-expanded')).toBe('true')
      expect(api.getCollectionMovers).toHaveBeenCalledTimes(1)
      wrapper.unmount()
    }
  })
})

describe('GameCollectionView rotation banner', () => {
  it('draws nothing when no rotation is coming up', async () => {
    const { wrapper } = await start('/collection/mtg')
    expect(api.getCollectionRotation).toHaveBeenCalledWith('token', 'mtg')
    expect(wrapper.find('[aria-label="Standard rotation"]').exists()).toBe(false)
  })

  it('names the cards, copies, value, date and sets, and links to those cards', async () => {
    api.getCollectionRotation.mockResolvedValue({
      data: {
        rotates_on: '2030-02-03',
        sets: [
          { code: 'aaa', name: 'Alpha Set' },
          { code: 'bbb', name: 'Beta Set' },
        ],
        unique_cards: 12,
        copies: 31,
        value_usd: '45.20',
        unpriced_cards: 1,
      },
    })
    const { wrapper } = await start('/collection/mtg')
    const banner = wrapper.get('[aria-label="Standard rotation"]')
    expect(banner.get('h2').text()).toBe('12 cards you own leave Standard on February 3, 2030')
    expect(banner.text()).toContain('31 copies worth $45.20 · 1 card has no price')
    expect(banner.text()).toContain('Sets leaving: Alpha Set and Beta Set.')
    expect(banner.get('a').attributes('href')).toBe('/collection/mtg/cards?leaving=standard')
  })
})
