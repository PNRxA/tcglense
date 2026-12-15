import { computed, type Ref, type WritableComputedRef } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { keepPreviousData, useQuery } from '@tanstack/vue-query'
import { getMarketTrends, type TrendMinPrice, type TrendWindow } from '@/lib/api'
import { PRICED_CATALOG_STALE_MS } from '@/lib/queryClient'
import { parseTrendsQuery, trendsQuery, type TrendsParams } from '@/lib/trends'

/**
 * The market-trends read. A PUBLIC catalog endpoint — the same for every visitor — so plain
 * `useQuery`, with the game, window and floor inside the key as refs so a change refetches.
 * Priced stale time: the figures move with each price capture. The previous answer is held
 * while a new window loads (`keepPreviousData`), so switching windows doesn't collapse the
 * page into skeletons; the view dims it via `isPlaceholderData`.
 */
export function useMarketTrendsQuery(
  game: Ref<string>,
  window: Ref<TrendWindow>,
  minPrice: Ref<TrendMinPrice>,
) {
  return useQuery({
    queryKey: ['trends', game, window, minPrice],
    queryFn: ({ signal }) => getMarketTrends(game.value, window.value, minPrice.value, signal),
    staleTime: PRICED_CATALOG_STALE_MS,
    placeholderData: keepPreviousData,
  })
}

type TrendsParamRefs = { [K in keyof TrendsParams]: WritableComputedRef<TrendsParams[K]> }

/**
 * The page's URL state — `?window=`, `?kind=sealed`, `?rank=pct`, `?min=` (see `lib/trends`) —
 * as writable refs, read reactively so back/forward and shared links restore the view. A write
 * **replaces** the history entry rather than pushing one: these are view toggles, and Back
 * should leave the page rather than walk every toggle. Other query keys (the shared card
 * modal's `?card=`) are kept.
 */
export function useTrendsParams(): TrendsParamRefs {
  const route = useRoute()
  const router = useRouter()
  const params = computed(() => parseTrendsQuery(route.query))

  function field<K extends keyof TrendsParams>(key: K): WritableComputedRef<TrendsParams[K]> {
    return computed({
      get: () => params.value[key],
      set: (value) => {
        if (params.value[key] === value) return
        void router.replace({ query: trendsQuery({ ...params.value, [key]: value }, route.query) })
      },
    })
  }

  return {
    window: field('window'),
    kind: field('kind'),
    rank: field('rank'),
    minPrice: field('minPrice'),
  }
}
