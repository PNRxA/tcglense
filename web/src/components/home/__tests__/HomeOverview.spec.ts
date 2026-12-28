import { beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { createPinia, setActivePinia } from 'pinia'
import { createMemoryHistory, createRouter } from 'vue-router'
import { useAuthStore } from '@/stores/auth'
import HomeOverview from '../HomeOverview.vue'

// Every read the overview makes, by the api function its hook calls. Each test overrides the
// ones it is about.
const api = vi.hoisted(() => {
  const read = () => vi.fn<(...args: unknown[]) => Promise<unknown>>()
  return {
    getCollectionSummary: read(),
    getCollectionProductSummary: read(),
    getCollectionValueChange: read(),
    getCollectionVisibility: read(),
    getCollectionMovers: read(),
    getReleaseCalendar: read(),
    getDecks: read(),
    getAlerts: read(),
    getWishlistSummary: read(),
    getWishlistProductSummary: read(),
    getWishlist: read(),
    getBinders: read(),
  }
})
vi.mock('@/lib/api', async (original) => ({
  ...(await original<typeof import('@/lib/api')>()),
  ...api,
}))
vi.mock('@/lib/api/decks', async (original) => ({
  ...(await original<typeof import('@/lib/api/decks')>()),
  getDecks: api.getDecks,
}))
vi.mock('@/lib/api/alerts', async (original) => ({
  ...(await original<typeof import('@/lib/api/alerts')>()),
  getAlerts: api.getAlerts,
}))

const PriceChartStub = { name: 'PriceChart', props: ['queryKey'], template: '<div data-chart />' }

const mover = (id: string, change_usd: string) => ({
  card: { id, name: `Card ${id}`, set_code: 'abc', collector_number: '1', has_image: false },
  quantity: 1,
  foil_quantity: 0,
  foil: false,
  price_now: '10.00',
  price_prev: '9.00',
  change_usd,
  change_pct: 1,
})
const deck = (id: number) => ({
  id,
  game: 'mtg',
  name: `Deck ${id}`,
  format: 'commander',
  card_count: 100,
  color_identity: null,
  commanders: [],
  value_usd: null,
})
const wanted = (id: number) => ({
  card: { id: `w${id}`, name: `Wanted ${id}`, has_image: false },
  quantity: 1,
  foil_quantity: 0,
})
const binder = (id: number) => ({
  id,
  game: 'mtg',
  name: `Binder ${id}`,
  color: '#336699',
  cover_slots: 0,
  linked: false,
  is_public: false,
  card_count: 5,
  value_usd: null,
  preview: [],
})
const alert = (over: object = {}) => ({
  id: 1,
  game: 'mtg',
  target: { kind: 'card', external_id: 'x', name: 'Smothering Tithe', current_price: '57.99' },
  finish: 'nonfoil',
  direction: 'above',
  threshold: '55.00',
  is_active: true,
  triggered: true,
  last_triggered_at: '2026-12-20T00:00:00Z',
  last_price: '57.99',
  ...over,
})
const NO_CARDS = {
  unique_cards: 0,
  total_cards: 0,
  total_value_usd: null,
  bulk_value_usd: null,
}
const NO_PRODUCTS = { unique_products: 0, total_products: 0, total_value_usd: null }

beforeEach(() => {
  localStorage.clear()
  api.getCollectionSummary.mockReset().mockResolvedValue({
    unique_cards: 80,
    total_cards: 216,
    total_value_usd: '100.00',
    bulk_value_usd: '5.00',
  })
  api.getCollectionProductSummary
    .mockReset()
    .mockResolvedValue({ unique_products: 2, total_products: 3, total_value_usd: '50.00' })
  api.getCollectionValueChange
    .mockReset()
    .mockResolvedValue({ total: { change_usd: '3.50', change_pct: 2.8, as_of: '2026-12-23' } })
  api.getCollectionVisibility
    .mockReset()
    .mockResolvedValue({ show_value_chart: true, show_movers: true })
  api.getCollectionMovers.mockReset().mockResolvedValue({
    week: { gainers: [mover('a', '1.00')], losers: [mover('b', '-4.00')] },
    sealed: { week: { gainers: [], losers: [] } },
  })
  api.getReleaseCalendar
    .mockReset()
    .mockResolvedValue({ from: '2026-01-01', to: '2026-02-01', sets: [], secret_lair_drops: [] })
  api.getDecks.mockReset().mockResolvedValue({ data: [1, 2, 3, 4].map(deck) })
  api.getAlerts.mockReset().mockResolvedValue({ data: [] })
  api.getWishlistSummary.mockReset().mockResolvedValue({
    unique_cards: 7,
    total_cards: 9,
    total_value_usd: '40.00',
    bulk_value_usd: '0.00',
  })
  api.getWishlistProductSummary
    .mockReset()
    .mockResolvedValue({ unique_products: 1, total_products: 2, total_value_usd: '20.00' })
  api.getWishlist.mockReset().mockResolvedValue({ data: [1, 2, 3, 4, 5, 6, 7].map(wanted) })
  api.getBinders.mockReset().mockResolvedValue({ data: [1, 2, 3, 4, 5, 6, 7].map(binder) })
})

async function mountOverview(token: string | null = 'token', game = 'mtg') {
  const pinia = createPinia()
  setActivePinia(pinia)
  useAuthStore().accessToken = token
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/:all(.*)*', component: { template: '<div />' } }],
  })
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const wrapper = mount(HomeOverview, {
    props: { game },
    global: {
      plugins: [pinia, router, [VueQueryPlugin, { queryClient }]],
      stubs: { PriceChart: PriceChartStub },
    },
  })
  await flushPromises()
  await flushPromises()
  return wrapper
}

function panel(wrapper: VueWrapper, title: string) {
  const found = wrapper.findAll('section').find((s) => s.find('h2').text() === title)
  if (!found) throw new Error(`no panel: ${title}`)
  return found
}
const titles = (wrapper: VueWrapper) => wrapper.findAll('h2').map((h) => h.text())
const hrefs = (wrapper: Pick<VueWrapper, 'findAll'>) =>
  wrapper.findAll('a').map((a) => a.attributes('href'))

describe('HomeOverview', () => {
  it('values cards and sealed together, with the movement and the shared chart key', async () => {
    const wrapper = await mountOverview()
    const block = panel(wrapper, 'Your collection')
    expect(block.text()).toContain('$150.00')
    expect(block.text()).toContain('+$3.50')
    expect(block.text()).toContain('216')
    expect(hrefs(block)).toContain('/collection/mtg')
    expect(block.findComponent(PriceChartStub).props('queryKey')).toEqual([
      'collection-value-history',
      'mtg',
    ])
  })

  it('keeps the stored window changeable when it has no captures to compare', async () => {
    localStorage.setItem('tcglense_collection_change_window', 'three_year')
    api.getCollectionValueChange.mockResolvedValue({
      total: { change_usd: null, change_pct: null, as_of: null },
    })
    const block = panel(await mountOverview(), 'Your collection')
    expect(block.text()).toContain('No change data')
    expect(block.find('[aria-label="Change window: 3Y"]').exists()).toBe(true)
  })

  it('ranks movers by the size of the move, up or down', async () => {
    const wrapper = await mountOverview()
    const rows = panel(wrapper, 'Movers in your collection').findAll('li')
    expect(rows.map((row) => row.find('p').text())).toEqual(['Card b', 'Card a'])
    // "More movers" lands on the collection with that section open.
    expect(hrefs(panel(wrapper, 'Movers in your collection'))).toContain(
      '/collection/mtg?insight=movers',
    )
  })

  it('shows the three latest decks and links the rest', async () => {
    const block = panel(await mountOverview(), 'Your decks')
    expect(block.findAll('li')).toHaveLength(3)
    expect(hrefs(block)).toEqual(['/decks/mtg', '/decks/mtg/1', '/decks/mtg/2', '/decks/mtg/3'])
    expect(block.text()).toContain('All 4 decks')
  })

  it('costs the wish list, cards and sealed together, and shows its latest cards', async () => {
    const block = panel(await mountOverview(), 'Your wish list')
    expect(block.text()).toContain('$60.00')
    expect(block.get('dl').text()).toMatch(/Cards wanted\s*9.*Sealed wanted\s*2/)
    expect(hrefs(block)).toEqual([
      '/wishlist/mtg',
      ...[1, 2, 3, 4, 5, 6].map((id) => `/cards/mtg/cards/w${id}`),
    ])
  })

  it('shows a sealed-only wish list as its figures', async () => {
    api.getWishlistSummary.mockResolvedValue(NO_CARDS)
    api.getWishlist.mockResolvedValue({ data: [] })
    const block = panel(await mountOverview(), 'Your wish list')
    expect(block.text()).toContain('$20.00')
    expect(hrefs(block)).toEqual(['/wishlist/mtg'])
  })

  it('never costs a wish list with one kind missing', async () => {
    api.getWishlistProductSummary.mockRejectedValueOnce(new Error('down'))
    const wrapper = await mountOverview()
    const block = panel(wrapper, 'Your wish list')
    expect(block.text()).toContain("Couldn't load your wish list.")
    expect(block.text()).not.toContain('$40.00')

    await block.get('button').trigger('click')
    await flushPromises()
    expect(panel(wrapper, 'Your wish list').text()).toContain('$60.00')
  })

  it('shows the latest binders, and more of them when the row is whole', async () => {
    const wide = panel(await mountOverview(), 'Your binders')
    expect(hrefs(wide)).toEqual([
      '/binders/mtg',
      ...[1, 2, 3, 4, 5, 6].map((id) => `/binders/mtg/${id}`),
    ])
    expect(wide.text()).toContain('All 7 binders')
    expect(wide.classes()).toContain('xl:col-span-2')

    // Without movers the Secret Lairs sit beside it — unless the game has none.
    api.getCollectionVisibility.mockResolvedValue({ show_value_chart: true, show_movers: false })
    const narrow = panel(await mountOverview(), 'Your binders')
    expect(narrow.findAll('li')).toHaveLength(4)
    expect(narrow.classes()).not.toContain('xl:col-span-2')
    const other = await mountOverview('token', 'other')
    expect(panel(other, 'Your binders').classes()).toContain('xl:col-span-2')
    expect(titles(other)).not.toContain('Upcoming Secret Lairs')
  })

  it('splits the calendar into sets and Secret Lairs, off one request', async () => {
    const drop = (n: number) => ({
      slug: `d${n}`,
      title: `Drop ${n}`,
      set_code: 'sld',
      released_at: '2099-02-01',
      sale: null,
      products: [],
    })
    api.getReleaseCalendar.mockResolvedValue({
      from: '2099-01-01',
      to: '2099-06-30',
      sets: [
        {
          set: { code: 'abc', name: 'Big Set' },
          released_at: '2099-03-01',
          secret_lair: false,
          products: [],
        },
      ],
      secret_lair_drops: [1, 2, 3, 4, 5, 6].map(drop),
    })
    const wrapper = await mountOverview()
    const sets = panel(wrapper, 'Upcoming releases')
    expect(sets.text()).toContain('Big Set')
    expect(sets.text()).not.toContain('Drop')
    const lairs = panel(wrapper, 'Upcoming Secret Lairs')
    expect(lairs.text()).toContain('Drop 4')
    expect(lairs.text()).not.toContain('Drop 5')
    expect(lairs.text()).toContain('2 more Secret Lairs')
    expect(lairs.text()).not.toContain('Big Set')
    expect(hrefs(lairs)).toContain('/releases/mtg?type=secret_lair')
    expect(api.getReleaseCalendar).toHaveBeenCalledTimes(1)
  })

  it('offers a way to start an empty wish list and binder shelf', async () => {
    api.getWishlistSummary.mockResolvedValue(NO_CARDS)
    api.getWishlistProductSummary.mockResolvedValue(NO_PRODUCTS)
    api.getWishlist.mockResolvedValue({ data: [] })
    api.getBinders.mockResolvedValue({ data: [] })
    const wrapper = await mountOverview()
    expect(hrefs(panel(wrapper, 'Your wish list'))).toEqual([
      '/wishlist/mtg',
      '/scan?to=wishlist',
      '/cards/mtg',
    ])
    expect(panel(wrapper, 'Your binders').text()).toContain('No binders yet')
  })

  it('helps a brand-new account start, and asks for no analytics', async () => {
    api.getCollectionSummary.mockResolvedValue(NO_CARDS)
    api.getCollectionProductSummary.mockResolvedValue(NO_PRODUCTS)
    api.getDecks.mockResolvedValue({ data: [] })
    const wrapper = await mountOverview()
    expect(titles(wrapper)).toEqual([
      'Start your collection',
      'Upcoming releases',
      'Your decks',
      'Your wish list',
      'Your binders',
      'Upcoming Secret Lairs',
    ])
    expect(hrefs(panel(wrapper, 'Start your collection'))).toEqual([
      '/scan?to=collection',
      '/collection/mtg',
      '/cards/mtg',
    ])
    expect(panel(wrapper, 'Your decks').text()).toContain('No decks yet')
    expect(wrapper.find('[data-chart]').exists()).toBe(false)
    expect(api.getCollectionValueChange).not.toHaveBeenCalled()
    expect(api.getCollectionMovers).not.toHaveBeenCalled()
  })

  it('counts a sealed-only collection as a collection', async () => {
    api.getCollectionSummary.mockResolvedValue(NO_CARDS)
    expect(titles(await mountOverview())).toContain('Your collection')
  })

  it('never totals one kind alone when the other failed to load', async () => {
    api.getCollectionProductSummary.mockRejectedValueOnce(new Error('down'))
    const wrapper = await mountOverview()
    const block = panel(wrapper, 'Your collection')
    expect(block.text()).toContain("Couldn't load your collection.")
    expect(block.text()).not.toContain('$100.00')

    await block.get('button').trigger('click')
    await flushPromises()
    expect(panel(wrapper, 'Your collection').text()).toContain('$150.00')
  })

  it('fails one block at a time', async () => {
    api.getDecks.mockRejectedValue(new Error('down'))
    api.getCollectionMovers.mockRejectedValue(new Error('down'))
    api.getBinders.mockRejectedValue(new Error('down'))
    api.getWishlist.mockRejectedValue(new Error('down'))
    api.getReleaseCalendar.mockRejectedValue(new Error('down'))
    const wrapper = await mountOverview()
    expect(panel(wrapper, 'Your decks').text()).toContain("Couldn't load your decks.")
    expect(panel(wrapper, 'Your binders').text()).toContain("Couldn't load your binders.")
    expect(panel(wrapper, 'Your wish list').text()).toContain("Couldn't load your wish list.")
    expect(panel(wrapper, 'Movers in your collection').text()).toContain("Couldn't load movers.")
    expect(panel(wrapper, 'Upcoming releases').text()).toContain("Couldn't load releases.")
    expect(panel(wrapper, 'Upcoming Secret Lairs').text()).toContain("Couldn't load Secret Lairs.")
    expect(panel(wrapper, 'Your collection').text()).toContain('$150.00')
  })

  it('holds its loading state, and every private read, until the session is back', async () => {
    const wrapper = await mountOverview(null)
    for (const title of [
      'Your collection',
      'Movers in your collection',
      'Your decks',
      'Your wish list',
      'Your binders',
    ]) {
      expect(panel(wrapper, title).find('[role="status"]').exists()).toBe(true)
    }
    expect(api.getCollectionSummary).not.toHaveBeenCalled()
    expect(api.getAlerts).not.toHaveBeenCalled()
    expect(api.getWishlist).not.toHaveBeenCalled()
    expect(api.getBinders).not.toHaveBeenCalled()
  })

  it('respects the hidden chart and movers of the collection page', async () => {
    api.getCollectionVisibility.mockResolvedValue({ show_value_chart: false, show_movers: false })
    const wrapper = await mountOverview()
    expect(wrapper.find('[data-chart]').exists()).toBe(false)
    expect(titles(wrapper)).not.toContain('Movers in your collection')
  })

  it('shows an alert only while an active one is triggered', async () => {
    api.getAlerts.mockResolvedValue({
      data: [alert({ triggered: false }), alert({ id: 2, is_active: false })],
    })
    expect(hrefs(await mountOverview())).not.toContain('/alerts')

    api.getAlerts.mockResolvedValue({ data: [alert(), alert({ id: 2 })] })
    const notice = (await mountOverview()).get('a[href="/alerts"]').text()
    expect(notice).toContain('Smothering Tithe is now $57.99')
    expect(notice).toContain('at or above $55.00')
    expect(notice).toContain('1 more')
  })
})
