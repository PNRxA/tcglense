<script setup lang="ts">
import { computed, toRef } from 'vue'
import { History } from '@lucide/vue'
import PageBreadcrumbs from '@/components/PageBreadcrumbs.vue'
import ChangeWindowToggle from '@/components/shared/ChangeWindowToggle.vue'
import SetsScopeToggle from '@/components/collection/SetsScopeToggle.vue'
import TrendBucketTable from '@/components/trends/TrendBucketTable.vue'
import TrendMovers from '@/components/trends/TrendMovers.vue'
import TrendSetList from '@/components/trends/TrendSetList.vue'
import TrendSummary from '@/components/trends/TrendSummary.vue'
import TrendsSkeleton from '@/components/trends/TrendsSkeleton.vue'
import { Button } from '@/components/ui/button'
import { useGameName } from '@/composables/useCatalog'
import { useMarketTrends } from '@/composables/useTrends'
import { bucketColor } from '@/lib/holdingBreakdown'
import { reprintsPath } from '@/lib/reprints'
import { usePageMeta } from '@/lib/seo'
import {
  DEFAULT_TREND_WINDOW,
  TREND_WINDOW_OPTIONS,
  bucketRows,
  priceTierLabel,
  rarityLabel,
  trendsPath,
} from '@/lib/trends'

// The market trends page: what moved across every card printing (or sealed product) in a game
// between two daily price snapshots — the market's total value (window-independent), the
// compared value and breadth over the window, its biggest movers by dollars or percent, the
// singles split by rarity and by price tier, and the sets on the move. The catalog-wide twin
// of the collection landing's "Biggest movers" panel (whose rows and window picker it shares).
// Public and the same for every visitor; the whole view state lives in the URL
// (`useTrendsParams`), so a link reopens the same view.
const props = defineProps<{ game: string }>()
const game = toRef(props, 'game')
const gameName = useGameName(game)
const { params, query, singles, series, summary, empty, dateLine, answeredWindow, moversExpanded } =
  useMarketTrends(game)

const showSealed = computed({
  get: () => params.kind.value === 'sealed',
  set: (sealed: boolean) => (params.kind.value = sealed ? 'sealed' : 'singles'),
})
const rarityRows = computed(() => bucketRows(singles.value?.by_rarity ?? [], rarityLabel))
const tierRows = computed(() => bucketRows(singles.value?.by_price_tier ?? [], priceTierLabel))
const raritySwatch = (key: string) => bucketColor('rarity', key)

usePageMeta({
  title: () => `${gameName.value} market trends`,
  description: () =>
    `What's moving in ${gameName.value} prices — the total market value, the biggest card ` +
    `and sealed-product gainers and losers, market breadth, and trends by rarity, price tier ` +
    `and set, from a day to three years.`,
  canonicalPath: () => trendsPath(game.value),
})
</script>

<template>
  <div class="mx-auto max-w-6xl px-4 py-10">
    <PageBreadcrumbs :items="[{ label: 'Market trends', to: '/trends' }, { label: gameName }]" />

    <header class="mb-6 flex flex-wrap items-end justify-between gap-4">
      <div class="min-w-0">
        <h1 class="text-3xl font-semibold tracking-tight">{{ gameName }} market trends</h1>
        <p class="text-muted-foreground mt-2 text-sm">
          {{ dateLine ?? 'What moved across every priced card and sealed product.' }}
        </p>
        <RouterLink
          :to="reprintsPath(game)"
          class="text-muted-foreground hover:text-foreground mt-1 inline-block text-xs underline-offset-2 hover:underline"
        >
          Reprint watch →
        </RouterLink>
      </div>
      <div class="flex max-w-full flex-wrap items-center gap-2">
        <SetsScopeToggle v-model="showSealed" collected-label="Singles" second-label="Sealed" />
        <ChangeWindowToggle
          v-model="params.window.value"
          :options="TREND_WINDOW_OPTIONS"
          label="Trend window"
        />
      </div>
    </header>

    <TrendsSkeleton v-if="query.isPending.value" />
    <p v-else-if="query.isError.value || !series" class="text-destructive py-12">
      Couldn't load market trends. Please retry.
    </p>
    <div
      v-else
      class="space-y-6 transition-opacity"
      :class="query.isPlaceholderData.value ? 'opacity-60' : ''"
      :aria-busy="query.isPlaceholderData.value"
    >
      <TrendSummary
        v-if="summary?.as_of"
        :series="summary"
        :window="answeredWindow"
        :kind="params.kind.value"
      />
      <div
        v-if="empty"
        class="bg-card flex flex-col items-center rounded-xl border px-6 py-16 text-center"
      >
        <History class="text-muted-foreground size-8" aria-hidden="true" />
        <p class="mt-3 font-medium">Not enough price history for this window yet.</p>
        <p class="text-muted-foreground mt-1 max-w-md text-sm">
          Prices are captured once a day; this window needs a capture from before the history
          starts, so there are no movers to show. Try a shorter window.
        </p>
        <Button
          v-if="params.window.value !== DEFAULT_TREND_WINDOW"
          variant="outline"
          size="sm"
          class="mt-4"
          @click="params.window.value = DEFAULT_TREND_WINDOW"
        >
          Show the last 7 days
        </Button>
      </div>
      <template v-else>
        <TrendMovers
          v-model:rank="params.rank.value"
          v-model:min-price="params.minPrice.value"
          v-model:expanded="moversExpanded"
          :game="game"
          :series="series"
          :min-price-usd="query.data.value?.min_price_usd ?? '1.00'"
        />
        <template v-if="params.kind.value === 'singles' && singles">
          <div class="grid gap-6 lg:grid-cols-2">
            <TrendBucketTable
              title="By rarity"
              key-label="Rarity"
              :rows="rarityRows"
              :swatch="raritySwatch"
            />
            <TrendBucketTable title="By price tier" key-label="Start price" :rows="tierRows" />
          </div>
          <section class="bg-card rounded-xl border p-4 shadow-sm">
            <h2 class="text-base font-semibold">Sets on the move</h2>
            <p class="text-muted-foreground mt-0.5 text-xs">
              Summed singles value by percent, among sets with at least
              {{ singles.set_min_priced }} priced printings.
            </p>
            <div class="mt-4 grid gap-x-6 gap-y-4 sm:grid-cols-2">
              <TrendSetList :game="game" :sets="singles.sets_up" direction="up" />
              <TrendSetList :game="game" :sets="singles.sets_down" direction="down" />
            </div>
          </section>
        </template>
      </template>
    </div>
  </div>
</template>
