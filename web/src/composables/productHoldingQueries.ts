import type { Ref } from 'vue'
import { keepPreviousData, useQueryClient, type QueryClient } from '@tanstack/vue-query'
import type {
  ApiError,
  CollectionQuantities,
  OwnedCountsMap,
  ProductHoldingPage,
  ProductHoldingSet,
  ProductHoldingSummary,
} from '@/lib/api'
import { BUILDABLE_KEY } from '@/composables/useBuildablePrecons'
import { useBatchCounts, type SetHoldingVars } from '@/composables/holdingQueries'
import {
  deferHoldingRefetch,
  isHoldingListFrozen,
  refetchUnlessFrozen,
} from '@/composables/holdingListFreeze'
import { useAuthedMutation, useAuthedQuery } from '@/lib/queries'

export const PRODUCT_HOLDING_PAGE_SIZE = 60

interface ProductHoldingQueriesConfig {
  prefix: 'collection' | 'wishlist'
  /** Collection product writes also change its value-history and movers analytics. */
  invalidateAnalytics?: boolean
  getList: (
    token: string,
    game: string,
    params?: { page?: number; pageSize?: number; set?: string },
  ) => Promise<ProductHoldingPage>
  getListSets: (token: string, game: string) => Promise<{ data: ProductHoldingSet[] }>
  getEntry: (token: string, game: string, id: string) => Promise<CollectionQuantities>
  getSummary: (token: string, game: string) => Promise<ProductHoldingSummary>
  getCounts: (token: string, game: string, ids: string[]) => Promise<OwnedCountsMap>
  setEntry: (
    token: string,
    game: string,
    id: string,
    body: CollectionQuantities,
  ) => Promise<CollectionQuantities>
}

/** Shared vue-query engine for collection and wish-list sealed-product holdings. */
export function makeProductHoldingQueries(cfg: ProductHoldingQueriesConfig) {
  const listKey = `${cfg.prefix}-products`
  const entryKey = `${cfg.prefix}-product-entry`
  const countsKey = `${cfg.prefix}-product-counts`

  /** A page of the user's held sealed products, optionally scoped to one set (`set`, the
   * set-scoped browse view) — when passed it rides the query key so a set change refetches,
   * and unscoped callers keep the plain `[listKey, game, page]` key. */
  function useProductsQuery(game: Ref<string>, page: Ref<number>, set?: Ref<string | undefined>) {
    const options = {
      queryKey: set ? [listKey, game, page, set] : [listKey, game, page],
      queryFn: (token: string) =>
        cfg.getList(token, game.value, {
          page: page.value,
          pageSize: PRODUCT_HOLDING_PAGE_SIZE,
          set: set?.value,
        }),
      placeholderData: keepPreviousData,
      // Never re-lay the grid out under an open quick-add popover: a background refetch is
      // deferred while one is open and replayed when it closes (see `holdingListFreeze`).
      refetchOnWindowFocus: refetchUnlessFrozen,
      refetchOnReconnect: refetchUnlessFrozen,
    }
    return useAuthedQuery<ProductHoldingPage>(options)
  }

  /** Every set the user holds sealed products in (newest first), unpaginated — the set tiles
   * the holding landing clicks through. The key sits under the same `[listKey, game]` prefix as
   * the flat list, so `invalidate`'s prefix invalidation of `[listKey, game]` already refreshes
   * it after any product write. */
  function useProductSetsQuery(game: Ref<string>) {
    const options = {
      queryKey: [listKey, game, 'sets'],
      queryFn: (token: string) => cfg.getListSets(token, game.value),
      refetchOnWindowFocus: refetchUnlessFrozen,
      refetchOnReconnect: refetchUnlessFrozen,
    }
    return useAuthedQuery<{ data: ProductHoldingSet[] }>(options)
  }

  function useEntryQuery(
    game: Ref<string>,
    id: Ref<string>,
    opts: { enabled?: Ref<boolean>; staleTime?: number } = {},
  ) {
    const options = {
      queryKey: [entryKey, game, id],
      queryFn: (token: string) => cfg.getEntry(token, game.value, id.value),
      enabled: opts.enabled,
      staleTime: opts.staleTime,
    }
    return useAuthedQuery<CollectionQuantities>(options)
  }

  function useSummaryQuery(game: Ref<string>) {
    const options = {
      queryKey: [listKey, game, 'summary'],
      queryFn: (token: string) => cfg.getSummary(token, game.value),
      refetchOnWindowFocus: refetchUnlessFrozen,
      refetchOnReconnect: refetchUnlessFrozen,
    }
    return useAuthedQuery<ProductHoldingSummary>(options)
  }

  function useCounts(game: Ref<string>, products: Ref<{ id: string }[]>) {
    return useBatchCounts(countsKey, cfg.getCounts, game, products)
  }

  function invalidate(qc: QueryClient, game: string, opts: { entryId?: string } = {}) {
    // `[listKey, game]` prefix-covers the grid, its set tiles and its summary — everything a
    // refetch re-lays-out. While a quick-add popover is open over one of those tiles, mark it
    // stale but skip the refetch and replay it on close: a grid that reflows under an anchored
    // panel drags it out from under the finger already reaching for a stepper. The
    // order-independent counts/entry keys repaint in place, so they always refetch.
    const frozen = isHoldingListFrozen()
    qc.invalidateQueries({
      queryKey: [listKey, game],
      ...(frozen ? { refetchType: 'none' as const } : {}),
    })
    if (frozen) deferHoldingRefetch([listKey, game])
    qc.invalidateQueries({ queryKey: [countsKey, game] })
    qc.invalidateQueries({
      queryKey: opts.entryId ? [entryKey, game, opts.entryId] : [entryKey, game],
    })
    if (cfg.invalidateAnalytics) {
      qc.invalidateQueries({ queryKey: ['collection-value-history', game] })
      qc.invalidateQueries({ queryKey: ['collection-value-change', game] })
      qc.invalidateQueries({ queryKey: ['collection-movers', game] })
      qc.invalidateQueries({ queryKey: ['collection-rotation', game] })
      // "What can I build" (issue #762) rides the same Collection analytics cache server-side,
      // whose key a sealed write moves too — keep the client in step with it.
      qc.invalidateQueries({ queryKey: [BUILDABLE_KEY, game] })
    }
  }

  function useSetEntryMutation() {
    const qc = useQueryClient()
    const options = {
      mutationFn: (token: string, vars: SetHoldingVars) =>
        cfg.setEntry(token, vars.game, vars.id, {
          quantity: vars.quantity,
          foil_quantity: vars.foil_quantity,
        }),
      onSuccess: (data: CollectionQuantities, vars: SetHoldingVars) => {
        qc.setQueryData([entryKey, vars.game, vars.id], data)
      },
      onSettled: (
        _data: CollectionQuantities | undefined,
        _error: ApiError | null,
        vars: SetHoldingVars,
      ) => {
        invalidate(qc, vars.game, { entryId: vars.id })
      },
    }
    return useAuthedMutation<CollectionQuantities, SetHoldingVars>(options)
  }

  return {
    useProductsQuery,
    useProductSetsQuery,
    useEntryQuery,
    useSummaryQuery,
    useCounts,
    invalidate,
    useSetEntryMutation,
  }
}
