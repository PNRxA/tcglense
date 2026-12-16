import { computed, ref, watch, type Ref, type WritableComputedRef } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { useQuery } from '@tanstack/vue-query'
import { getMarketTrends, type MarketTrends, type TrendMinPrice, type TrendWindow } from '@/lib/api'
import { PRICED_CATALOG_STALE_MS } from '@/lib/queryClient'
import {
  asTrendWindow,
  comparisonLine,
  parseTrendsQuery,
  summarySeries,
  trendsQuery,
  type TrendsParams,
} from '@/lib/trends'

/**
 * The market-trends read. A PUBLIC catalog endpoint — the same for every visitor — so plain
 * `useQuery`, with the game, window and floor inside the key as refs so a change refetches.
 * Priced stale time: the figures move with each price capture. The previous answer is held
 * while a new window or floor loads, so switching doesn't collapse the page into skeletons; the
 * view dims it via `isPlaceholderData` and labels it with the window it actually answered. The
 * hold is same-game only: another game's figures are never shown under this game's title, so a
 * game change goes back to the skeleton.
 */
export function useMarketTrendsQuery(
  game: Ref<string>,
  window: Ref<TrendWindow>,
  minPrice: Ref<TrendMinPrice>,
) {
  // The options are a computed so `placeholderData` is a NEW function whenever the game
  // changes: query-core reuses a placeholder result without re-running a function it has
  // already seen (same identity), which would carry game A's held figures on to game B when
  // the game changes while a window switch is still loading.
  return useQuery(
    computed(() => {
      const current = game.value
      return {
        queryKey: ['trends', current, window.value, minPrice.value] as const,
        queryFn: ({ signal }: { signal: AbortSignal }) =>
          getMarketTrends(current, window.value, minPrice.value, signal),
        staleTime: PRICED_CATALOG_STALE_MS,
        placeholderData: (
          previous: MarketTrends | undefined,
          previousQuery: { queryKey: readonly unknown[] } | undefined,
        ) => (previousQuery?.queryKey[1] === current ? previous : undefined),
      }
    }),
  )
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

/**
 * The trends page's engine: the URL state, the read it drives, and the series the reader is
 * looking at (singles or sealed — both ride every response, so that switch never refetches).
 * `empty` is the API's own "the history doesn't reach back this far" signal (`baseline: null`),
 * judged per series — sealed has its own capture cadence. `answeredWindow` is the window the
 * figures on screen answered (the response's own, so a held placeholder keeps its label while
 * the URL has already moved on). `moversExpanded` is the movers' "Show more" state: per-view and
 * deliberately not in the URL, collapsing again whenever the lists change (game, window, kind,
 * ranking or floor). `summary` is the series as the summary tiles read it (`summarySeries`:
 * a body cached from before `total` existed reads as no total).
 */
export function useMarketTrends(game: Ref<string>) {
  const params = useTrendsParams()
  const query = useMarketTrendsQuery(game, params.window, params.minPrice)
  const data = computed(() => query.data.value)
  const singles = computed(() => data.value?.singles ?? null)
  const series = computed(() =>
    data.value ? (params.kind.value === 'sealed' ? data.value.sealed : data.value.singles) : null,
  )
  const summary = computed(() => (series.value ? summarySeries(series.value) : null))
  const empty = computed(() => series.value != null && series.value.baseline == null)
  const dateLine = computed(() => (series.value ? comparisonLine(series.value) : null))
  const answeredWindow = computed(() => asTrendWindow(data.value?.window) ?? params.window.value)
  const moversExpanded = ref(false)
  watch(
    [game, params.window, params.kind, params.rank, params.minPrice],
    () => (moversExpanded.value = false),
  )
  return {
    params,
    query,
    data,
    singles,
    series,
    summary,
    empty,
    dateLine,
    answeredWindow,
    moversExpanded,
  }
}
