import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { createPinia, setActivePinia } from 'pinia'
import { createMemoryHistory, createRouter, RouterView } from 'vue-router'
import CardExportMenu from '@/components/cards/CardExportMenu.vue'
import { useAuthStore } from '@/stores/auth'
import { makeCard } from '@/test/fixtures'
import CollectionBrowseView from '../CollectionBrowseView.vue'
import WishlistBrowseView from '../WishlistBrowseView.vue'

// The browse views over the real engine and query hooks, with the API mocked: the leaving-Standard
// filter's round trip from the URL to the wire and the export, and back off again.
const api = vi.hoisted(() => {
  const read = () => vi.fn<(...args: unknown[]) => Promise<unknown>>()
  return {
    listGames: read(),
    listSets: read(),
    listAllCards: read(),
    getCollection: read(),
    getCollectionSummary: read(),
    getCollectionOwned: read(),
    getWishlist: read(),
    getWishlistSummary: read(),
    getWishlistCounts: read(),
  }
})
vi.mock('@/lib/api', async (original) => ({
  ...(await original<typeof import('@/lib/api')>()),
  ...api,
}))

let mounted: VueWrapper | undefined

beforeEach(() => {
  localStorage.clear()
  for (const read of Object.values(api)) read.mockReset().mockResolvedValue({ data: [], total: 0 })
  const page = {
    data: [{ card: makeCard('c1', { name: 'Goblin' }), quantity: 2, foil_quantity: 0 }],
    page: 1,
    page_size: 60,
    total: 300,
    has_more: true,
  }
  api.getCollection.mockResolvedValue(page)
  api.getWishlist.mockResolvedValue(page)
  api.getCollectionOwned.mockResolvedValue({})
  api.getWishlistCounts.mockResolvedValue({})
})
afterEach(() => {
  mounted?.unmount()
  mounted = undefined
})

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
      { path: '/collection/:game/cards', component: CollectionBrowseView, props: true },
      { path: '/wishlist/:game/cards', component: WishlistBrowseView, props: true },
      { path: '/:all(.*)*', component: { template: '<div />' } },
    ],
  })
  await router.push(path)
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  mounted = mount(RouterView, {
    global: {
      plugins: [pinia, router, [VueQueryPlugin, { queryClient }]],
      stubs: { CollectionGrid: true, CardGrid: true },
    },
  })
  await flushPromises()
  await flushPromises()
  return { wrapper: mounted, router }
}

const REMOVE = '[aria-label="Remove the Leaving Standard filter"]'
const lastParams = () => api.getCollection.mock.lastCall![2] as Record<string, unknown>

describe('the collection browse’s leaving-Standard filter', () => {
  it('goes from the URL to the listing, the count line and the export', async () => {
    const { wrapper } = await start('/collection/mtg/cards?leaving=standard&copies=2-&page=2')
    expect(lastParams()).toMatchObject({ leavingStandard: true, minCopies: 2, page: 2 })
    expect(wrapper.text()).toContain('300 cards leaving Standard with 2 or more copies')
    expect(wrapper.getComponent(CardExportMenu).props('leavingStandard')).toBe(true)
  })

  it('survives a sort and is dropped with the page by its own chip', async () => {
    const { wrapper, router } = await start('/collection/mtg/cards?leaving=standard')
    wrapper.getComponent({ name: 'CardSortMenu' }).vm.$emit('update:modelValue', 'name:asc')
    await flushPromises()
    expect(router.currentRoute.value.query).toEqual({ leaving: 'standard', sort: 'name:asc' })

    await router.replace({ query: { ...router.currentRoute.value.query, page: '3', q: 'elf' } })
    await flushPromises()
    await wrapper.get(REMOVE).trigger('click')
    await flushPromises()
    expect(router.currentRoute.value.query).toEqual({ sort: 'name:asc', q: 'elf' })
    expect(lastParams().leavingStandard).toBeUndefined()
    expect(wrapper.find(REMOVE).exists()).toBe(false)
  })

  it('reads as off in show-ghosts, whose toggle drops the key', async () => {
    const ghosts = await start('/collection/mtg/cards?leaving=standard&ghosts=1')
    expect(ghosts.wrapper.find(REMOVE).exists()).toBe(false)
    expect(api.getCollection).not.toHaveBeenCalled()
    ghosts.wrapper.unmount()

    const { wrapper, router } = await start('/collection/mtg/cards?leaving=standard')
    wrapper.getComponent({ name: 'GhostToggle' }).vm.$emit('toggle', true)
    await flushPromises()
    expect(router.currentRoute.value.query).toEqual({ ghosts: '1' })
  })

  it('is ignored on the wish list', async () => {
    const { wrapper } = await start('/wishlist/mtg/cards?leaving=standard')
    expect(wrapper.find(REMOVE).exists()).toBe(false)
    const params = api.getWishlist.mock.lastCall![2] as Record<string, unknown>
    expect(params.leavingStandard).toBeUndefined()
  })
})
