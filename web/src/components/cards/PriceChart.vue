<script setup lang="ts">
import { computed, defineAsyncComponent, h, ref } from 'vue'
import { keepPreviousData, useQuery } from '@tanstack/vue-query'
import { Loader2 } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { Skeleton } from '@/components/ui/skeleton'
import { useCurrency } from '@/composables/useCurrency'
import { listSets, type CardSet, type PriceRange } from '@/lib/api'
import { STRUCTURAL_CATALOG_STALE_MS } from '@/lib/queryClient'

// The shared price-history chart + range picker, used by both card and sealed-product
// detail pages. It's fed a `fetcher` (which takes the selected range and returns the USD
// series) and a base `queryKey`; the range is appended to that key so a range change
// refetches under a distinct cache entry. This wrapper owns the query, range state + the
// range buttons, and the pending/error/empty branches; the unovis chart body lives in
// PriceChartInner, loaded lazily so unovis stays off every detail route's critical chunk
// AND the query fires in parallel with that chunk fetch. The two USD fields are all the
// chart requires, so any series carrying them — a card's `PricePoint` (with unused eur/tix)
// or a product's `ProductPricePoint` — satisfies it; a card's optional `usd_etched` (issue
// #676) adds a third line where the printing is priced in it.
interface PricePointLike {
  date: string
  usd: string | null
  usd_foil: string | null
  usd_etched?: string | null
}
const props = withDefaults(
  defineProps<{
    /** Base cache key (without the range); the selected range is appended. */
    queryKey: readonly unknown[]
    /** Fetch the USD price series for the given range. */
    fetcher: (range: PriceRange) => Promise<{ data: PricePointLike[] }>
    /** Card heading + range-group label. Defaults to the price-history wording; the
     * collection value chart overrides it. */
    title?: string
    /** Message shown when the selected range has no plottable data. */
    emptyText?: string
    /** Plot a single USD line with no foil series. */
    singleSeries?: boolean
    /** Optional semantic names for the two generic USD fields. Collection analytics uses
     * these to label its Cards and Sealed products lines. */
    seriesLabels?: { primary: string; secondary: string }
    /** Show a clickable legend that toggles each line on/off. Opt-in — the card detail chart
     * enables it as the regular/foil key and the collection value chart to switch its
     * Cards / Sealed products lines; the sealed-product chart is single-series instead. */
    toggleable?: boolean
    /** Game id. When set, the chart overlays set-release markers (a dashed rule + the set's
     * logo at each notable release in the plotted window) so price moves read against the
     * drops that drove them. All three surfaces (card, sealed product, collection) pass it. */
    game?: string
    /** Render without the card frame and title — for a caller that already frames it (the
     * collection landing's collapsible "Collection value" section). The range group keeps
     * `title` as its accessible label. */
    frameless?: boolean
  }>(),
  {
    title: 'Price history',
    emptyText: 'No price history for this range.',
    frameless: false,
  },
)
const money = useCurrency()

// The game's set list feeds the release markers; keyed identically to `useSetsQuery` so it
// rides the same warm cache as the catalog/collection set views rather than a second fetch.
// Only fetched when a `game` is provided (the marker-enabled surfaces).
const setsQuery = useQuery({
  queryKey: ['sets', computed(() => props.game ?? '')],
  queryFn: ({ signal }) => listSets(props.game as string, signal),
  enabled: computed(() => !!props.game),
  staleTime: STRUCTURAL_CATALOG_STALE_MS,
})
const sets = computed<CardSet[]>(() => (props.game ? (setsQuery.data.value?.data ?? []) : []))

// The chart body is a separate chunk so unovis never bloats a detail route; a Skeleton
// (reduced-motion aware, like every other placeholder) stands in immediately (delay 0)
// while that chunk loads.
const chartSkeleton = () => h(Skeleton, { class: 'h-64 w-full rounded-xl', 'aria-hidden': 'true' })
const PriceChartInner = defineAsyncComponent({
  loader: () => import('@/components/cards/PriceChartInner.vue'),
  loadingComponent: chartSkeleton,
  delay: 0,
})

// Selectable time window; longer ranges come back downsampled from the API. We default
// to 30 days — a daily (un-downsampled) window — so a young series shows every captured
// day. The 1y+ ranges bucket to weekly/coarser and keep only the last day per bucket,
// which collapses a handful of same-week days into a single point (misreads as "no
// history" on a fresh deployment).
const range = ref<PriceRange>('30d')
const RANGE_OPTIONS: { value: PriceRange; label: string }[] = [
  { value: '7d', label: '7D' },
  { value: '30d', label: '30D' },
  { value: '1y', label: '1Y' },
  { value: '2y', label: '2Y' },
  { value: '3y', label: '3Y' },
  { value: 'all', label: 'All' },
]
function selectRange(value: PriceRange) {
  range.value = value
}

// Public price-history endpoint, so a plain useQuery (no auth wrapper). Refs go straight
// into the queryKey so a card-to-card navigation (or a range change) refetches;
// keepPreviousData holds the current chart on screen while the next range loads instead
// of flashing the loading skeleton.
const query = useQuery({
  queryKey: computed(() => [...props.queryKey, range.value]),
  queryFn: () => props.fetcher(range.value),
  placeholderData: keepPreviousData,
})

const series = computed<PricePointLike[]>(() =>
  (query.data.value?.data ?? []).map((point) => ({
    ...point,
    usd: money.convertUsd(point.usd),
    usd_foil: money.convertUsd(point.usd_foil),
    usd_etched: money.convertUsd(point.usd_etched ?? null),
  })),
)

// "Empty" for a range means nothing plottable — either no rows at all, or (for the collection
// series) every row null because no holding has a captured price anywhere in the window.
// Either way the chart body would draw a blank frame, so show emptyText instead.
const isEmpty = computed(
  () =>
    !query.isPending.value &&
    !query.isError.value &&
    !series.value.some((p) => p.usd != null || p.usd_foil != null || p.usd_etched != null),
)
</script>

<template>
  <!-- One markup either way: `frameless` swaps the card frame for plain blocks and drops the
       title, so the framed and frameless charts can never draw different bodies. -->
  <component :is="props.frameless ? 'div' : Card">
    <component
      :is="props.frameless ? 'div' : CardHeader"
      :class="props.frameless ? 'mb-4' : undefined"
    >
      <div class="flex flex-wrap items-center justify-between gap-2">
        <CardTitle v-if="!props.frameless" class="text-sm font-semibold">
          <h2>{{ props.title }}</h2>
        </CardTitle>
        <div
          class="bg-muted/50 inline-flex items-center gap-1 rounded-lg p-0.5"
          :class="props.frameless ? 'ml-auto' : undefined"
          role="group"
          :aria-label="`${props.title} range`"
        >
          <Button
            v-for="opt in RANGE_OPTIONS"
            :key="opt.value"
            type="button"
            :variant="range === opt.value ? 'secondary' : 'ghost'"
            size="sm"
            class="h-8 px-2.5 text-xs font-medium"
            :aria-pressed="range === opt.value"
            @click="selectRange(opt.value)"
          >
            <!-- In-flight cue on the just-picked range while its data loads (keepPreviousData
                 keeps the old chart up, so `isPlaceholderData` is the honest signal). -->
            <Loader2
              v-if="range === opt.value && query.isPlaceholderData.value"
              class="animate-spin"
            />
            {{ opt.label }}
          </Button>
        </div>
      </div>
    </component>
    <component :is="props.frameless ? 'div' : CardContent">
      <Skeleton v-if="query.isPending.value" class="h-64 w-full rounded-xl" aria-hidden="true" />
      <p v-else-if="query.isError.value" class="text-muted-foreground py-12 text-sm">
        Couldn't load price history.
      </p>
      <p v-else-if="isEmpty" class="text-muted-foreground py-12 text-sm">
        {{ props.emptyText }}
      </p>

      <PriceChartInner
        v-else
        :series="series"
        :range="range"
        :currency="money.displayCurrency.value"
        :single-series="props.singleSeries"
        :series-labels="props.seriesLabels"
        :toggleable="props.toggleable"
        :sets="sets"
        :game="props.game"
      />
    </component>
  </component>
</template>
