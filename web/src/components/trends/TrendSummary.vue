<script setup lang="ts">
import { computed } from 'vue'
import StatChangeLine from '@/components/shared/StatChangeLine.vue'
import TrendBreadthBar from '@/components/trends/TrendBreadthBar.vue'
import { useCurrency } from '@/composables/useCurrency'
import type { TrendStats, TrendWindow } from '@/lib/api'
import { statsChange } from '@/lib/trends'

// The market summary tiles over one series (singles or sealed): the summed value of every
// item compared across both dates with its movement (the market "index"), the breadth — how
// many rose, held and fell, with a proportional bar — and how many items the figures cover.
// Every figure is the API's own (`TrendStats`); this only words it.
const props = defineProps<{
  stats: TrendStats
  window: TrendWindow
  asOf: string | null
  /** What an item is, plural ("printings", "products"). */
  noun: string
}>()

const money = useCurrency()
const totalNow = computed(() => money.formatUsd(props.stats.total_now) ?? '—')
const totalPrev = computed(() => money.formatUsd(props.stats.total_prev))
const change = computed(() => statsChange(props.stats, money.formatUsd, props.window, props.asOf))
const count = (n: number) => n.toLocaleString()
</script>

<template>
  <dl class="grid gap-3 sm:grid-cols-3">
    <div class="bg-card rounded-xl border p-4 shadow-sm">
      <dt class="text-muted-foreground text-xs font-medium tracking-wide uppercase">
        Market value
      </dt>
      <dd class="mt-1">
        <p class="text-2xl font-semibold tracking-tight tabular-nums">{{ totalNow }}</p>
        <StatChangeLine v-if="change" :change="change" />
        <p v-if="totalPrev" class="text-muted-foreground mt-1 text-xs tabular-nums">
          from {{ totalPrev }} · one copy of each
        </p>
      </dd>
    </div>
    <div class="bg-card rounded-xl border p-4 shadow-sm">
      <dt class="text-muted-foreground text-xs font-medium tracking-wide uppercase">Breadth</dt>
      <dd class="mt-1">
        <p class="flex flex-wrap items-baseline gap-x-3 gap-y-1 text-sm tabular-nums">
          <span class="text-success text-2xl font-semibold tracking-tight">
            {{ count(stats.up) }}
            <span class="text-sm font-medium">up</span>
          </span>
          <span class="text-destructive text-2xl font-semibold tracking-tight">
            {{ count(stats.down) }}
            <span class="text-sm font-medium">down</span>
          </span>
          <span class="text-muted-foreground">{{ count(stats.unchanged) }} unchanged</span>
        </p>
        <TrendBreadthBar :stats="stats" class="mt-3" />
      </dd>
    </div>
    <div class="bg-card rounded-xl border p-4 shadow-sm">
      <dt class="text-muted-foreground text-xs font-medium tracking-wide uppercase">Priced</dt>
      <dd class="mt-1">
        <p class="text-2xl font-semibold tracking-tight tabular-nums">{{ count(stats.priced) }}</p>
        <p class="text-muted-foreground mt-1 text-xs">{{ noun }} compared across both dates</p>
      </dd>
    </div>
  </dl>
</template>
