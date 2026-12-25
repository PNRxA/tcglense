<script setup lang="ts">
import { computed } from 'vue'
import { ChevronDown } from '@lucide/vue'
import BulkThresholdPopover from '@/components/collection/BulkThresholdPopover.vue'
import HoldingStatList from '@/components/shared/HoldingStatList.vue'
import StatChangeLine from '@/components/shared/StatChangeLine.vue'
import { useCurrency } from '@/composables/useCurrency'
import type { HoldingsLandingState } from '@/composables/useHoldingsLanding'
import type { CollectionValueChange, MoverWindow } from '@/lib/api'
import { BULK_STAT_KEY, overviewStats } from '@/lib/holdingOverview'
import { sumUsd } from '@/lib/money'
import { DEFAULT_CHANGE_WINDOW, describeValueChange } from '@/lib/valueChange'

// The landings' value card: what everything held is worth (cards and sealed products together),
// how it moved, the counts behind it, and, given a `chart` slot, its history. Collection and wish
// list draw the same card; only the collection has a movement, a bulk slice and a history.
//
// The chart's read is one of the rate-limited analytics reads, so it is mounted (and fetched) only
// while `chartOpen`. It opens at the foot of the card: nothing above it depends on that state, so
// the figures and the button stay where they are.
const props = defineProps<{
  landing: HoldingsLandingState
  /** The movement over `changeWindow`, per kind and rolled up; absent where none is read. */
  valueChange?: CollectionValueChange
  valueChangePending?: boolean
}>()
const changeWindow = defineModel<MoverWindow>('changeWindow')
const chartOpen = defineModel<boolean>('chartOpen', { default: false })

const { summary, productSummary, withBulk, countNoun, handle } = props.landing
const money = useCurrency()

const total = computed(() =>
  money.formatUsd(sumUsd(summary.value?.total_value_usd, productSummary.value?.total_value_usd)),
)
const describe = (change: Parameters<typeof describeValueChange>[0]) =>
  describeValueChange(change, money.formatUsd, changeWindow.value ?? DEFAULT_CHANGE_WINDOW)
// The rolled-up movement needs both summaries: with one missing, the figure above it would be one
// kind's value under both kinds' movement.
const totalChange = computed(() =>
  summary.value && productSummary.value ? describe(props.valueChange?.total) : null,
)
const stats = computed(() =>
  overviewStats({
    cards: summary.value,
    products: productSummary.value,
    formatUsd: money.formatUsd,
    withBulk,
    changePending: props.valueChangePending,
    cardsChange: describe(props.valueChange?.cards),
    sealedChange: describe(props.valueChange?.sealed),
  }),
)
</script>

<template>
  <section
    class="bg-card flex min-w-0 flex-col rounded-xl border shadow-sm"
    :aria-label="countNoun === 'wanted' ? 'Wish list value' : 'Collection value'"
  >
    <div class="p-4 md:p-5 xl:flex xl:items-start xl:gap-8">
      <div class="shrink-0">
        <h2 class="text-muted-foreground text-sm">
          {{ countNoun === 'wanted' ? 'Total cost' : 'Collection value' }}
        </h2>
        <div class="flex flex-wrap items-baseline gap-x-4 gap-y-1">
          <p
            v-if="total"
            class="font-heading text-3xl font-bold tracking-tight tabular-nums md:text-4xl"
            data-testid="holding-total"
          >
            {{ total }}
          </p>
          <p v-else class="text-muted-foreground py-1 text-lg">No prices yet</p>
          <StatChangeLine
            v-if="totalChange || (total && changeWindow !== undefined)"
            :change="totalChange"
            :window="changeWindow"
            :pending="valueChangePending"
            :pickable="changeWindow !== undefined"
            @pick="changeWindow = $event"
          />
        </div>
      </div>
      <HoldingStatList
        v-model:change-window="changeWindow"
        :items="stats"
        size="sm"
        class="mt-4 min-w-0 gap-x-3! border-t pt-4 md:gap-x-8! xl:mt-0 xl:border-t-0 xl:border-l xl:pt-0 xl:pl-8"
      >
        <template #label-action="{ item }">
          <!-- The reader's own threshold: meaningless beside somebody else's collection. -->
          <BulkThresholdPopover v-if="item.key === BULK_STAT_KEY && !handle" />
        </template>
      </HoldingStatList>
    </div>
    <div v-if="$slots.chart" class="border-t">
      <button
        type="button"
        class="hover:bg-muted/40 focus-visible:ring-ring/50 flex min-h-11 w-full items-center justify-between gap-3 px-4 py-2 text-left text-sm font-medium transition-colors outline-none focus-visible:ring-3 md:px-5"
        :class="chartOpen ? '' : 'rounded-b-xl'"
        :aria-expanded="chartOpen"
        @click="chartOpen = !chartOpen"
      >
        Value over time
        <ChevronDown
          class="text-muted-foreground size-4 shrink-0 transition-transform"
          :class="chartOpen ? 'rotate-180' : ''"
          aria-hidden="true"
        />
      </button>
      <!-- As tall as the loaded chart with its legend, so the page below settles at once. -->
      <div v-if="chartOpen" class="min-h-89 px-4 pb-4 md:px-5">
        <slot name="chart" />
      </div>
    </div>
  </section>
</template>
