import { describe, expect, it, vi } from 'vitest'
import { defineComponent, h, nextTick, ref, type Ref } from 'vue'
import { flushPromises, mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import type {
  CollectionQuantities,
  CollectionSet,
  CollectionSummary,
  HoldingBreakdown,
} from '@/lib/api'
import { makeHoldingQueries } from '@/composables/holdingQueries'
import { useBulkThresholdStore } from '@/stores/bulkThreshold'

// The read hooks gate on a signed-in session and fetch through `authFetch`; stand in a
// signed-in store so the summary query actually runs (the invalidation tests never touch it).
vi.mock('@/stores/auth', () => ({
  useAuthStore: () => ({
    isAuthenticated: true,
    authFetch: <T>(fn: (token: string) => Promise<T>) => fn('token'),
  }),
}))

const counts: CollectionQuantities = { quantity: 0, foil_quantity: 0 }

function queries(
  prefix: 'collection' | 'wishlist',
  overrides: Partial<Parameters<typeof makeHoldingQueries>[0]> = {},
) {
  return makeHoldingQueries({
    prefix,
    countsKey: prefix === 'collection' ? 'collection-owned' : 'wishlist-counts',
    getList: vi.fn<() => never>(),
    getSetDrops: vi.fn<() => never>(),
    getSetSubtypes: vi.fn<() => never>(),
    getSummary: vi.fn<() => never>(),
    getSets: vi.fn<() => never>(),
    getBreakdown: vi.fn<() => never>(),
    getEntry: vi.fn<() => Promise<CollectionQuantities>>(async () => counts),
    getCounts: vi.fn<() => never>(),
    setEntry: vi.fn<() => Promise<CollectionQuantities>>(async () => counts),
    withBulkThreshold: prefix === 'collection',
    invalidateCollectionAnalytics: prefix === 'collection',
    deferListRefetch: prefix === 'wishlist',
    ...overrides,
  })
}

function invalidatedKeys(prefix: 'collection' | 'wishlist') {
  const client = new QueryClient()
  const invalidate = vi.spyOn(client, 'invalidateQueries')
  queries(prefix).invalidate(client, 'mtg', { entryId: '123' })
  return invalidate.mock.calls.flatMap(([filters]) =>
    typeof filters === 'object' && filters !== null ? [filters.queryKey] : [],
  )
}

describe('holding invalidation', () => {
  it('refreshes the breakdown after a write on either surface', () => {
    // The breakdown panel (issue #680) slices the summary beside it, so a per-card edit
    // must refetch both — on the wish list too, whose breakdown rides its own server cache.
    expect(invalidatedKeys('collection')).toContainEqual(['collection-breakdown', 'mtg'])
    expect(invalidatedKeys('wishlist')).toContainEqual(['wishlist-breakdown', 'mtg'])
  })

  it('keeps the price-history analytics collection-only', () => {
    expect(invalidatedKeys('collection')).toContainEqual(['collection-value-history', 'mtg'])
    expect(invalidatedKeys('collection')).toContainEqual(['collection-value-change', 'mtg'])
    expect(invalidatedKeys('wishlist')).not.toContainEqual(['collection-value-history', 'mtg'])
    expect(invalidatedKeys('wishlist')).not.toContainEqual(['collection-value-change', 'mtg'])
  })

  it('refreshes the rotation banner on a collection write only', () => {
    expect(invalidatedKeys('collection')).toContainEqual(['collection-rotation', 'mtg'])
    expect(invalidatedKeys('wishlist')).not.toContainEqual(['collection-rotation', 'mtg'])
  })

  it("refreshes the decks' shared-cards read on a collection write only (issue #762)", () => {
    // Which decks fight over a held card is their demand against the collection: one more
    // copy bought can settle it. The wish list holds no copies, so it never touches it.
    expect(invalidatedKeys('collection')).toContainEqual(['deck-shared', 'mtg'])
    expect(invalidatedKeys('wishlist')).not.toContainEqual(['deck-shared', 'mtg'])
  })

  it('refreshes "what can I build" on a collection write only (issue #762)', () => {
    // The precon ranking and a precon's missing list are collection analytics reads: the
    // whole family (`['collection-buildable', game, …]`) goes. Imports and adding a deck or
    // precon to the collection invalidate through this same helper.
    expect(invalidatedKeys('collection')).toContainEqual(['collection-buildable', 'mtg'])
    expect(invalidatedKeys('wishlist')).not.toContainEqual(['collection-buildable', 'mtg'])
  })

  it("refreshes the binders' collection-derived reads on a collection write only", () => {
    // A linked binder's "not in collection" flags and gap-fill dry run read the collection,
    // and the card modal edits it with the binder page still mounted. The wish list holds
    // no copies, so it never touches a binder.
    expect(invalidatedKeys('collection')).toContainEqual(['binder', 'mtg'])
    expect(invalidatedKeys('collection')).toContainEqual(['binder-import-preview', 'mtg'])
    expect(invalidatedKeys('wishlist')).not.toContainEqual(['binder', 'mtg'])
    expect(invalidatedKeys('wishlist')).not.toContainEqual(['binder-import-preview', 'mtg'])
  })
})

describe('the leaving-Standard filter', () => {
  it('rides the wire while on, and refetches when it flips', async () => {
    const getList = vi.fn<(...args: unknown[]) => Promise<never>>(() => new Promise(() => {}))
    const leavingStandard = ref(true)
    await mountHook(() =>
      queries('collection', { getList }).useListQuery(
        ref('mtg'),
        ref(1),
        ref(''),
        ref('updated:desc'),
        undefined,
        { leavingStandard },
      ),
    )
    expect(getList).toHaveBeenLastCalledWith(
      'token',
      'mtg',
      expect.objectContaining({ leavingStandard: true }),
    )
    leavingStandard.value = false
    await settle()
    expect(getList).toHaveBeenCalledTimes(2)
    expect(getList).toHaveBeenLastCalledWith(
      'token',
      'mtg',
      expect.objectContaining({ leavingStandard: undefined }),
    )
  })
})

describe('collection summary across a bulk-threshold change', () => {
  // The landing's in-place threshold cog lives inside the stats the summary feeds: if a
  // threshold-only key change blanked the summary while it refetched, the stats (and the open
  // popover with them) would unmount. The previous answer stands in until the new one lands —
  // but only for the same scope: another game's figures never stand in.
  it('keeps the previous summary for a threshold-only change, not for a new game', async () => {
    setActivePinia(createPinia())
    localStorage.clear()
    const pending: Array<(value: CollectionSummary) => void> = []
    const getSummary = vi.fn<(...args: unknown[]) => Promise<CollectionSummary>>(
      () => new Promise<CollectionSummary>((resolve) => pending.push(resolve)),
    )
    const summary = (bulk: string) =>
      ({
        unique_cards: 3,
        total_cards: 4,
        total_value_usd: '10.00',
        bulk_value_usd: bulk,
      }) as CollectionSummary
    const { useSummaryQuery } = queries('collection', { getSummary })
    const game = ref('mtg')
    let query!: ReturnType<typeof useSummaryQuery>
    const Host = defineComponent({
      setup() {
        query = useSummaryQuery(game as Ref<string>)
        return () => h('div')
      },
    })
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    mount(Host, { global: { plugins: [[VueQueryPlugin, { queryClient: client }]] } })
    await flushPromises()
    pending.shift()!(summary('1.00'))
    await flushPromises()
    expect(query.data.value?.bulk_value_usd).toBe('1.00')

    useBulkThresholdStore().setCents(250)
    await nextTick()
    await flushPromises()
    expect(getSummary).toHaveBeenCalledTimes(2)
    expect(getSummary.mock.calls[1]).toEqual(['token', 'mtg', undefined, false, 250])
    // Mid-refetch: still the old figures, flagged as a placeholder, never pending.
    expect(query.isPending.value).toBe(false)
    expect(query.isPlaceholderData.value).toBe(true)
    expect(query.data.value?.bulk_value_usd).toBe('1.00')
    pending.shift()!(summary('2.50'))
    await flushPromises()
    expect(query.isPlaceholderData.value).toBe(false)
    expect(query.data.value?.bulk_value_usd).toBe('2.50')

    game.value = 'other'
    await nextTick()
    await flushPromises()
    expect(query.isPending.value).toBe(true)
    expect(query.data.value).toBeUndefined()
  })
})

// A pending-promise fetcher: every call parks its resolver so a spec decides when (and with
// what) each fetch lands — the window where a placeholder is (or isn't) showing.
function deferredFetcher<T>() {
  const pending: Array<(value: T) => void> = []
  const fn = vi.fn<(...args: unknown[]) => Promise<T>>(
    () => new Promise<T>((resolve) => pending.push(resolve)),
  )
  const resolveNext = (value: T) => pending.shift()!(value)
  return { fn, resolveNext }
}

// Mount a host running `use` (a hook from a fresh collection factory), with a fresh pinia and
// an empty localStorage so the threshold starts at the $1 default.
async function mountHook<R>(use: () => R): Promise<R> {
  setActivePinia(createPinia())
  localStorage.clear()
  let result!: R
  const Host = defineComponent({
    setup() {
      result = use()
      return () => h('div')
    },
  })
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  mount(Host, { global: { plugins: [[VueQueryPlugin, { queryClient: client }]] } })
  await flushPromises()
  return result
}

async function settle() {
  await nextTick()
  await flushPromises()
}

const summaryWith = (bulk: string) =>
  ({
    unique_cards: 3,
    total_cards: 4,
    total_value_usd: '10.00',
    bulk_value_usd: bulk,
  }) as CollectionSummary

describe('the bulk-threshold placeholder never crosses a scope', () => {
  it('drops a showing placeholder when the game changes before its refetch lands', async () => {
    // query-core reuses a showing placeholder without re-asking the `placeholderData`
    // function while that function's identity is unchanged — so a scope change mid-refetch
    // must hand it a new function, or the old game's figures stick.
    const { fn: getSummary, resolveNext } = deferredFetcher<CollectionSummary>()
    const game = ref('mtg')
    const query = await mountHook(() =>
      queries('collection', { getSummary }).useSummaryQuery(game as Ref<string>),
    )
    resolveNext(summaryWith('1.00'))
    await flushPromises()

    useBulkThresholdStore().setCents(250)
    await settle()
    expect(query.isPlaceholderData.value).toBe(true)

    game.value = 'other'
    await settle()
    expect(getSummary).toHaveBeenLastCalledWith('token', 'other', undefined, false, 250)
    expect(query.isPlaceholderData.value).toBe(false)
    expect(query.data.value).toBeUndefined()
    expect(query.isPending.value).toBe(true)
  })

  it('gives a set-code change on the summary no placeholder', async () => {
    const { fn: getSummary, resolveNext } = deferredFetcher<CollectionSummary>()
    const set = ref<string | undefined>(undefined)
    const query = await mountHook(() =>
      queries('collection', { getSummary }).useSummaryQuery(ref('mtg'), set),
    )
    resolveNext(summaryWith('1.00'))
    await flushPromises()

    set.value = 'neo'
    await settle()
    expect(query.isPlaceholderData.value).toBe(false)
    expect(query.data.value).toBeUndefined()
    expect(query.isPending.value).toBe(true)
  })

  it('gives an include-related change on the summary no placeholder', async () => {
    const { fn: getSummary, resolveNext } = deferredFetcher<CollectionSummary>()
    const includeRelated = ref(false)
    const query = await mountHook(() =>
      queries('collection', { getSummary }).useSummaryQuery(ref('mtg'), ref('neo'), {
        includeRelated,
      }),
    )
    resolveNext(summaryWith('1.00'))
    await flushPromises()

    includeRelated.value = true
    await settle()
    expect(query.isPlaceholderData.value).toBe(false)
    expect(query.data.value).toBeUndefined()
    expect(query.isPending.value).toBe(true)
  })
})

describe('sets and breakdown across a bulk-threshold change', () => {
  it('keeps the previous sets for a threshold-only change', async () => {
    const { fn: getSets, resolveNext } = deferredFetcher<{ data: CollectionSet[] }>()
    const query = await mountHook(() => queries('collection', { getSets }).useSetsQuery(ref('mtg')))
    const first = { data: [] as CollectionSet[] }
    resolveNext(first)
    await flushPromises()

    useBulkThresholdStore().setCents(500)
    await settle()
    expect(getSets).toHaveBeenLastCalledWith('token', 'mtg', 500)
    expect(query.isPending.value).toBe(false)
    expect(query.isPlaceholderData.value).toBe(true)
    expect(query.data.value).toEqual(first)
  })

  it('keeps the previous breakdown for a threshold-only change', async () => {
    const { fn: getBreakdown, resolveNext } = deferredFetcher<HoldingBreakdown>()
    const query = await mountHook(() =>
      queries('collection', { getBreakdown }).useBreakdownQuery(ref('mtg')),
    )
    const first = { summary: summaryWith('1.00') } as unknown as HoldingBreakdown
    resolveNext(first)
    await flushPromises()

    useBulkThresholdStore().setCents(500)
    await settle()
    expect(getBreakdown).toHaveBeenLastCalledWith('token', 'mtg', 500)
    expect(query.isPending.value).toBe(false)
    expect(query.isPlaceholderData.value).toBe(true)
    expect(query.data.value).toEqual(first)
  })
})
