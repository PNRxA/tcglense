<script setup lang="ts">
import { computed, ref, toRef } from 'vue'
import HomePanel from '@/components/home/HomePanel.vue'
import HomeRowsSkeleton from '@/components/home/HomeRowsSkeleton.vue'
import MoverLists from '@/components/shared/MoverLists.vue'
import { useMarketTrendsQuery } from '@/composables/useTrends'
import type { TrendMinPrice, TrendWindow } from '@/lib/api'
import { DEFAULT_TREND_WINDOW, trendsPath } from '@/lib/trends'
import { DEFAULT_MOVER_MIN_PRICE, changeWindowSentence } from '@/lib/valueChange'

// The week's biggest price moves across every card: the top of the market trends page's opening
// lists, off that page's own request. Public, so the signed-out Home can lead with it.
const props = defineProps<{ game: string }>()
const SHOWN = 4
const game = toRef(props, 'game')
const query = useMarketTrendsQuery(
  game,
  ref<TrendWindow>(DEFAULT_TREND_WINDOW),
  ref<TrendMinPrice>(DEFAULT_MOVER_MIN_PRICE),
)
const gainers = computed(() => query.data.value?.singles.gainers.slice(0, SHOWN) ?? [])
// Nothing captured far enough back to compare with, which is not the same as nothing moving.
const noHistory = computed(() => query.data.value?.singles.baseline === null)
const losers = computed(() => query.data.value?.singles.losers.slice(0, SHOWN) ?? [])
</script>

<template>
  <HomePanel
    title="Biggest price movers"
    :to="trendsPath(game)"
    link-label="Market trends"
    :pending="query.isPending.value"
    :error="query.isError.value && !query.data.value ? 'Couldn\'t load price movers.' : null"
    @retry="query.refetch()"
  >
    <template #loading>
      <HomeRowsSkeleton :rows="SHOWN * 2" row-class="h-15" class="gap-x-6 gap-y-2 md:grid-cols-2" />
    </template>
    <template v-if="gainers.length || losers.length">
      <p class="text-muted-foreground -mt-2 mb-3 text-xs">
        Price of one copy, {{ changeWindowSentence(DEFAULT_TREND_WINDOW) }}
      </p>
      <!-- Three a side on a phone, where the two lists stack. -->
      <MoverLists
        :game="game"
        :gainers="gainers"
        :losers="losers"
        class="md:grid-cols-2 max-md:[&_li:nth-child(n+4)]:hidden"
      />
    </template>
    <p v-else-if="noHistory" class="text-muted-foreground py-6 text-sm">
      Not enough price history for this window yet. Prices are captured once a day.
    </p>
    <p v-else class="text-muted-foreground py-6 text-sm">
      No price has moved in the last 7 days. Prices are captured once a day.
    </p>
  </HomePanel>
</template>
