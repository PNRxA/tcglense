import { describe, expect, it, vi } from 'vitest'
import { defineComponent, h, nextTick, ref, type Ref } from 'vue'
import { flushPromises, mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import type { CollectionQuantities, CollectionSummary } from '@/lib/api'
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
