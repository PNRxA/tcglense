<script setup lang="ts">
import { computed } from 'vue'
import { Info } from '@lucide/vue'
import StatChangeLine from '@/components/shared/StatChangeLine.vue'
import TrendBreadthBar from '@/components/trends/TrendBreadthBar.vue'
import { useCurrency } from '@/composables/useCurrency'
import type { TrendWindow } from '@/lib/api'
import {
  comparedFromLine,
  comparedNote,
  statsChange,
  totalLine,
  type TrendKind,
  type TrendSummarySeries,
} from '@/lib/trends'

// The market summary tiles over one series (singles or sealed): the **total market value** —
// every item priced on the latest date, the same whichever window is picked — beside the
// window's **compared value** (only the items priced on both dates, so its change is
// like-for-like and its coverage shrinks as the window grows) and the breadth of that
// comparison, with one short note saying why the two figures differ. Every figure is the
// API's own; the wording is `lib/trends`'.
const props = defineProps<{
  series: TrendSummarySeries
  window: TrendWindow
  kind: TrendKind
}>()

const money = useCurrency()
const compared = computed(() => props.series.baseline != null)
// `total` is null for a body cached from before the field existed (`summarySeries`): the
// compared-only view, no total tile.
const totalOf = computed(() => (props.series.total?.as_of ? props.series.total : null))
const total = computed(() =>
  totalOf.value ? (money.formatUsd(totalOf.value.total_usd) ?? '—') : null,
)
const coverage = computed(() => (totalOf.value ? totalLine(totalOf.value, props.kind) : null))
const comparedNow = computed(() => money.formatUsd(props.series.market.total_now) ?? '—')
const fromLine = computed(() => comparedFromLine(props.series, money.formatUsd))
const change = computed(() =>
  statsChange(props.series.market, money.formatUsd, props.window, props.series.as_of),
)
const note = computed(() => comparedNote(props.series, props.kind))
const count = (n: number) => n.toLocaleString()
</script>

<template>
  <div class="space-y-3">
    <dl class="grid gap-3 sm:grid-cols-3">
      <div v-if="totalOf" class="bg-card rounded-xl border p-4 shadow-sm" data-testid="trend-total">
        <dt class="text-muted-foreground text-xs font-medium tracking-wide uppercase">
          Total market value
        </dt>
        <dd class="mt-1">
          <p class="text-2xl font-semibold tracking-tight tabular-nums">{{ total }}</p>
          <p v-if="coverage" class="text-muted-foreground mt-1 text-xs tabular-nums">
            {{ coverage }}
          </p>
          <p class="text-muted-foreground mt-0.5 text-xs">The same for every window.</p>
        </dd>
      </div>
      <div
        class="bg-card rounded-xl border p-4 shadow-sm"
        :class="compared ? '' : 'sm:col-span-2'"
        data-testid="trend-compared"
      >
        <dt class="text-muted-foreground text-xs font-medium tracking-wide uppercase">
          Compared value
        </dt>
        <dd v-if="compared" class="mt-1">
          <p class="text-2xl font-semibold tracking-tight tabular-nums">{{ comparedNow }}</p>
          <StatChangeLine v-if="change" :change="change" />
          <p v-if="fromLine" class="text-muted-foreground mt-1 text-xs tabular-nums">
            {{ fromLine }} · {{ count(series.market.priced) }} compared
          </p>
        </dd>
        <dd v-else class="mt-1">
          <p class="text-muted-foreground text-2xl font-semibold tracking-tight">—</p>
          <p class="text-muted-foreground mt-1 text-xs">
            The price history doesn't reach back this far yet, so nothing is compared. The total
            market value doesn't depend on the window.
          </p>
        </dd>
      </div>
      <div v-if="compared" class="bg-card rounded-xl border p-4 shadow-sm">
        <dt class="text-muted-foreground text-xs font-medium tracking-wide uppercase">Breadth</dt>
        <dd class="mt-1">
          <p class="flex flex-wrap items-baseline gap-x-3 gap-y-1 text-sm tabular-nums">
            <span class="text-success text-2xl font-semibold tracking-tight">
              {{ count(series.market.up) }}
              <span class="text-sm font-medium">up</span>
            </span>
            <span class="text-destructive text-2xl font-semibold tracking-tight">
              {{ count(series.market.down) }}
              <span class="text-sm font-medium">down</span>
            </span>
            <span class="text-muted-foreground">
              {{ count(series.market.unchanged) }} unchanged
            </span>
          </p>
          <TrendBreadthBar :stats="series.market" class="mt-3" />
        </dd>
      </div>
    </dl>
    <p v-if="note" class="text-muted-foreground flex gap-2 text-xs leading-relaxed">
      <Info class="mt-0.5 size-3.5 shrink-0" aria-hidden="true" />
      <span>{{ note }}</span>
    </p>
  </div>
</template>
