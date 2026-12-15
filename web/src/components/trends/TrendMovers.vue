<script setup lang="ts">
import { computed } from 'vue'
import MoverLists from '@/components/shared/MoverLists.vue'
import SegmentedToggle from '@/components/shared/SegmentedToggle.vue'
import { useCurrency } from '@/composables/useCurrency'
import type { SealedTrends, SinglesTrends, TrendMinPrice } from '@/lib/api'
import { TREND_MIN_PRICE_OPTIONS, type TrendRank } from '@/lib/trends'

// The market's biggest movers: gainers beside losers (the collection panel's MoverLists), ranked
// by dollar change or by percent change. Both rankings ride every response, so the $ / % switch
// is client-side; the % lists carry a baseline floor (the API's `min_price`) so penny items
// can't dominate them, and changing it is a new request — the view owns that through `minPrice`.
const props = defineProps<{
  game: string
  series: SinglesTrends | SealedTrends
  /** The floor the response applied, 2-dp USD (`MarketTrends.min_price_usd`). */
  minPriceUsd: string
}>()
const rank = defineModel<TrendRank>('rank', { required: true })
const minPrice = defineModel<TrendMinPrice>('minPrice', { required: true })

const RANK_OPTIONS = [
  { value: 'usd', label: '$ change' },
  { value: 'pct', label: '% change' },
] as const
const FLOOR_OPTIONS = TREND_MIN_PRICE_OPTIONS.map((opt) => ({
  value: String(opt.value),
  label: opt.label,
}))
const floor = computed({
  get: () => String(minPrice.value),
  set: (value: string) => {
    const picked = TREND_MIN_PRICE_OPTIONS.find((opt) => String(opt.value) === value)
    if (picked) minPrice.value = picked.value
  },
})

const money = useCurrency()
const gainers = computed(() =>
  rank.value === 'pct' ? props.series.pct_gainers : props.series.gainers,
)
const losers = computed(() =>
  rank.value === 'pct' ? props.series.pct_losers : props.series.losers,
)
const caption = computed(() =>
  rank.value === 'pct'
    ? `The ten biggest percentage moves among items worth at least ` +
      `${money.formatUsd(props.minPriceUsd) ?? props.minPriceUsd} at the start of the window.`
    : 'The ten biggest moves in dollars, one copy each. Foil marks a foil price.',
)
</script>

<template>
  <section class="bg-card rounded-xl border p-4 shadow-sm">
    <div class="flex flex-wrap items-start justify-between gap-3">
      <div class="min-w-0">
        <h2 class="text-base font-semibold">Biggest movers</h2>
        <p class="text-muted-foreground mt-0.5 text-xs">{{ caption }}</p>
      </div>
      <div class="flex flex-wrap items-center gap-2">
        <SegmentedToggle v-model="rank" :options="RANK_OPTIONS" label="Rank movers by" />
        <SegmentedToggle
          v-if="rank === 'pct'"
          v-model="floor"
          :options="FLOOR_OPTIONS"
          label="Minimum price at the start of the window"
        />
      </div>
    </div>
    <MoverLists :game="game" :gainers="gainers" :losers="losers" show-prev class="mt-4" />
  </section>
</template>
