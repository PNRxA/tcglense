import { beforeEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h, ref } from 'vue'
import { flushPromises, mount } from '@vue/test-utils'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import type { BinderDetail, PlaceBinderCardsResponse } from '@/lib/api'

// A binder write seeds the written binder's detail from its answer. An older GET of that
// detail still in flight (a mount revalidation, or the refetch the collection's invalidation
// starts when the write added to the collection) must not land afterwards and put the binder
// back as it stood; and a write that added to the collection must not have the collection's
// invalidation refetch the detail it just seeded. Pinned against a real QueryClient, with only
// the network stubbed.

vi.mock('@/stores/auth', () => ({
  useAuthStore: () => ({
    isAuthenticated: true,
    authFetch: <T>(fn: (token: string) => Promise<T>) => fn('token'),
  }),
}))

const api = vi.hoisted(() => ({
  getBinder: vi.fn<(...args: unknown[]) => Promise<unknown>>(),
  placeBinderCards: vi.fn<(...args: unknown[]) => Promise<unknown>>(),
  arrangeBinder: vi.fn<(...args: unknown[]) => Promise<unknown>>(),
  addBinderGapsToWishlist: vi.fn<(...args: unknown[]) => Promise<unknown>>(),
}))

vi.mock('@/lib/api/binders', async (importOriginal) => ({
  ...(await importOriginal<object>()),
  getBinder: api.getBinder,
  placeBinderCards: api.placeBinderCards,
  arrangeBinder: api.arrangeBinder,
  addBinderGapsToWishlist: api.addBinderGapsToWishlist,
}))

const {
  invalidateBinders,
  useAddBinderGapsToWishlistMutation,
  useArrangeBinderMutation,
  useBinderQuery,
  usePlaceBinderCardsMutation,
} = await import('@/composables/binderQueries')

function detail(name: string, id = 4): BinderDetail {
  return {
    id,
    game: 'mtg',
    name,
    description: null,
    color: '#64748b',
    rows: 3,
    cols: 3,
    cover_slots: 0,
    linked: true,
    is_public: false,
    handle: null,
    summary: {
      card_count: 0,
      value_usd: null,
      unpriced_count: 0,
      missing_count: 0,
      reserved_count: 0,
      reserved_value_usd: null,
      reserved_unpriced_count: 0,
      fillable_count: 0,
    },
    slots: [],
    reserved: [],
    created_at: '2024-01-01T00:00:00Z',
    updated_at: '2024-01-01T00:00:00Z',
  }
}

/** A promise settled from outside — a GET still on the wire. */
function deferred<T>() {
  let resolve!: (value: T) => void
  const promise = new Promise<T>((r) => (resolve = r))
  return { promise, resolve }
}

/** Run composables inside a mounted component wired to `qc`. */
function withQueryClient<T>(qc: QueryClient, setup: () => T): T {
  let result!: T
  mount(
    defineComponent({
      setup() {
        result = setup()
        return () => h('div')
      },
    }),
    { global: { plugins: [[VueQueryPlugin, { queryClient: qc }]] } },
  )
  return result
}

const KEY = ['binder', 'mtg', 4]

let qc: QueryClient
beforeEach(() => {
  qc = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  for (const fn of Object.values(api)) fn.mockReset()
})

describe('invalidateBinders seeding the written detail', () => {
  it('cancels an in-flight fetch so its older answer never overwrites the seed', async () => {
    const stale = deferred<BinderDetail>()
    api.getBinder.mockReturnValueOnce(stale.promise)
    const query = withQueryClient(qc, () => useBinderQuery(ref('mtg'), ref(4)))
    await flushPromises()
    expect(qc.getQueryState(KEY)?.fetchStatus).toBe('fetching')

    invalidateBinders(qc, 'mtg', { detail: detail('after the write') })
    stale.resolve(detail('before the write'))
    await flushPromises()

    expect(query.data.value?.name).toBe('after the write')
    const state = qc.getQueryState(KEY)
    expect(state).toMatchObject({ status: 'success', fetchStatus: 'idle', isInvalidated: false })
    expect(query.error.value).toBeNull()
  })

  it('leaves another binder’s in-flight fetch alone', async () => {
    const other = deferred<BinderDetail>()
    api.getBinder.mockReturnValueOnce(other.promise)
    const query = withQueryClient(qc, () => useBinderQuery(ref('mtg'), ref(5)))
    await flushPromises()

    invalidateBinders(qc, 'mtg', { detail: detail('written') })
    other.resolve(detail('five', 5))
    await flushPromises()

    expect(query.data.value?.name).toBe('five')
  })
})

describe('a placement that added to the collection', () => {
  it('seeds the written detail and never refetches it; other binders still go stale', async () => {
    api.getBinder.mockResolvedValueOnce(detail('before the write'))
    const query = withQueryClient(qc, () => useBinderQuery(ref('mtg'), ref(4)))
    await flushPromises()
    expect(query.data.value?.name).toBe('before the write')
    // Another binder's detail, cached: still marked stale by the placement.
    qc.setQueryData(['binder', 'mtg', 5], detail('five', 5))

    // A GET of binder 4 now would answer the old state late.
    const late = deferred<BinderDetail>()
    api.getBinder.mockReturnValue(late.promise)
    const res: PlaceBinderCardsResponse = {
      positions: [0],
      added_to_collection: 1,
      binder: detail('after the write'),
    }
    api.placeBinderCards.mockResolvedValueOnce(res)

    const place = withQueryClient(qc, () => usePlaceBinderCardsMutation())
    await place.mutateAsync({ game: 'mtg', binderId: 4, items: [] })
    late.resolve(detail('before the write'))
    await flushPromises()

    expect(query.data.value?.name).toBe('after the write')
    expect(qc.getQueryState(KEY)).toMatchObject({ fetchStatus: 'idle', isInvalidated: false })
    expect(api.getBinder).toHaveBeenCalledTimes(1)
    expect(qc.getQueryState(['binder', 'mtg', 5])?.isInvalidated).toBe(true)
  })
})

// A rearrangement moves only this binder's own slots, so other binders' "not in collection"
// flags (the linked allocation across binders) move only when it removed copies.
describe('an arrange', () => {
  async function arrange(removed: number) {
    qc.setQueryData(['binder', 'mtg', 5], detail('five', 5))
    api.arrangeBinder.mockResolvedValueOnce({
      moved: 3,
      removed,
      cleared: 0,
      binder: detail('arranged'),
    })
    const mutation = withQueryClient(qc, () => useArrangeBinderMutation())
    await mutation.mutateAsync({
      game: 'mtg',
      binderId: 4,
      body: { op: 'compact', from: 0 },
    })
    await flushPromises()
  }

  it('seeds the detail and leaves other binders alone after a pure move', async () => {
    await arrange(0)
    expect(api.arrangeBinder).toHaveBeenCalledWith('token', 'mtg', 4, { op: 'compact', from: 0 })
    expect(qc.getQueryData<BinderDetail>(KEY)?.name).toBe('arranged')
    expect(qc.getQueryState(['binder', 'mtg', 5])?.isInvalidated).toBe(false)
  })

  it('marks other binders stale when it removed copies', async () => {
    await arrange(2)
    expect(qc.getQueryData<BinderDetail>(KEY)?.name).toBe('arranged')
    expect(qc.getQueryState(['binder', 'mtg', 5])?.isInvalidated).toBe(true)
  })
})

// Adding a binder's gaps to the wish list writes the wish list only: the wish list's own
// invalidation runs (its list, summary and wanted-count badges), never the binder's or the
// collection's.
describe('adding the gaps to the wish list', () => {
  it('runs the wish list’s invalidation and leaves binders and the collection alone', async () => {
    for (const key of [
      ['wishlist', 'mtg'],
      ['wishlist-summary', 'mtg'],
      ['wishlist-counts', 'mtg'],
      ['binder', 'mtg', 4],
      ['collection', 'mtg'],
    ]) {
      qc.setQueryData(key, {})
    }
    api.addBinderGapsToWishlist.mockResolvedValueOnce({
      added: 3,
      cards_added: 2,
      already_wanted: 1,
      skipped_fillable: 0,
    })
    const add = withQueryClient(qc, () => useAddBinderGapsToWishlistMutation())
    await add.mutateAsync({ game: 'mtg', binderId: 4 })
    await flushPromises()

    expect(api.addBinderGapsToWishlist).toHaveBeenCalledWith('token', 'mtg', 4)
    expect(qc.getQueryState(['wishlist', 'mtg'])?.isInvalidated).toBe(true)
    expect(qc.getQueryState(['wishlist-summary', 'mtg'])?.isInvalidated).toBe(true)
    expect(qc.getQueryState(['wishlist-counts', 'mtg'])?.isInvalidated).toBe(true)
    expect(qc.getQueryState(['binder', 'mtg', 4])?.isInvalidated).toBe(false)
    expect(qc.getQueryState(['collection', 'mtg'])?.isInvalidated).toBe(false)
  })
})
