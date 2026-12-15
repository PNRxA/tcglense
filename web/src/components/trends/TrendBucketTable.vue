<script setup lang="ts">
import TrendBreadthBar from '@/components/trends/TrendBreadthBar.vue'
import { useCurrency } from '@/composables/useCurrency'
import type { TrendBucketRow } from '@/lib/trends'
import { changeDirection, formatSignedMoney, formatSignedPct } from '@/lib/valueChange'

// One breakdown of the singles market (by rarity, by price tier) as a compact table: each
// bucket's priced count, its breadth (up / down counts over a thin proportional bar) and its
// summed movement (percent, with the dollar change beneath). An empty bucket — the API always
// sends every price tier — reads as a dash rather than a 0.0% that looks like news.
// `swatch` optionally colours a dot before the label (the rarity tokens).
defineProps<{
  title: string
  rows: readonly TrendBucketRow[]
  /** The bucket column's header ("Rarity", "Baseline price"). */
  keyLabel: string
  swatch?: (key: string) => string | null
}>()

const money = useCurrency()
function tone(change: string) {
  const direction = changeDirection(change)
  if (direction === 'up') return 'text-success'
  if (direction === 'down') return 'text-destructive'
  return 'text-muted-foreground'
}
</script>

<template>
  <section class="bg-card min-w-0 rounded-xl border p-4 shadow-sm">
    <h3 class="text-sm font-semibold">{{ title }}</h3>
    <table class="mt-3 w-full text-sm">
      <thead>
        <tr class="text-muted-foreground text-left text-xs">
          <th scope="col" class="pb-2 font-medium">{{ keyLabel }}</th>
          <th scope="col" class="pb-2 text-right font-medium">Priced</th>
          <th scope="col" class="w-2/5 pb-2 pl-4 font-medium">Up / down</th>
          <th scope="col" class="pb-2 text-right font-medium">Change</th>
        </tr>
      </thead>
      <tbody>
        <tr v-for="row in rows" :key="row.key" class="border-t">
          <th scope="row" class="py-2 pr-2 text-left font-medium">
            <span class="flex items-center gap-2">
              <span
                v-if="swatch?.(row.key)"
                class="size-2.5 shrink-0 rounded-full"
                :style="{ backgroundColor: swatch(row.key) ?? undefined }"
                aria-hidden="true"
              />
              {{ row.label }}
            </span>
          </th>
          <td class="py-2 text-right tabular-nums">{{ row.stats.priced.toLocaleString() }}</td>
          <td class="py-2 pl-4">
            <template v-if="row.stats.priced > 0">
              <span class="flex justify-between text-xs tabular-nums">
                <span class="text-success">{{ row.stats.up }} up</span>
                <span class="text-destructive">{{ row.stats.down }} down</span>
              </span>
              <TrendBreadthBar :stats="row.stats" thin class="mt-1" />
            </template>
            <span v-else class="text-muted-foreground">—</span>
          </td>
          <td class="py-2 pl-2 text-right tabular-nums">
            <template v-if="row.stats.priced > 0">
              <span class="block font-semibold" :class="tone(row.stats.change_usd)">
                {{ formatSignedPct(row.stats.change_pct) ?? '—' }}
              </span>
              <span class="text-muted-foreground block text-xs">
                {{ formatSignedMoney(row.stats.change_usd, money.formatUsd) }}
              </span>
            </template>
            <span v-else class="text-muted-foreground">—</span>
          </td>
        </tr>
      </tbody>
    </table>
  </section>
</template>
