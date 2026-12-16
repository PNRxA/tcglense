<script setup lang="ts">
import { computed } from 'vue'
import { useCurrency } from '@/composables/useCurrency'
import type { PreconTypeRef, PreconYearStats } from '@/lib/api'
import { segmentsText, typeSeries, yearRows } from '@/lib/preconStats'

// Precons over time: one row per release year — a bar stacked by deck type, the year's deck
// count, and the median estimated value of its priced decks. Drawn as a real table, so the
// figures are the accessible text and the bar is decoration (each row also carries its type
// split as screen-reader text). Types take the validated chart tokens in order; past the
// palette the smallest fold into a neutral "Other" (`lib/preconStats`). Undated decks keep
// their own last row rather than being dropped.
const props = defineProps<{ byYear: PreconYearStats[]; byType: PreconTypeRef[] }>()

const money = useCurrency()
const series = computed(() => typeSeries(props.byType))
const rows = computed(() => yearRows(props.byYear, series.value))
const median = (raw: string | null) => (raw == null ? '—' : (money.formatUsd(raw) ?? '—'))
</script>

<template>
  <section class="bg-card rounded-xl border p-4 shadow-sm" aria-labelledby="precon-years">
    <h2 id="precon-years" class="text-base font-semibold">Precons over time</h2>
    <p class="text-muted-foreground mt-0.5 text-xs leading-relaxed">
      Decks released each year by type, with the median estimated value of the year's priced decks
      (their singles at today's prices).
    </p>
    <p v-if="!rows.length" class="text-muted-foreground mt-6 mb-2 text-sm">
      No preconstructed decks yet.
    </p>
    <template v-else>
      <ul class="mt-3 flex flex-wrap gap-x-4 gap-y-1 text-xs" aria-label="Deck types">
        <li v-for="s in series" :key="s.key" class="flex items-center gap-1.5">
          <span class="size-2.5 shrink-0 rounded-sm" :style="{ background: s.color }" />
          <span>{{ s.label }}</span>
          <span class="text-muted-foreground tabular-nums">{{ s.count.toLocaleString() }}</span>
        </li>
      </ul>
      <table class="mt-3 w-full text-sm">
        <caption class="sr-only">
          Preconstructed decks per release year, by type, with the median estimated value
        </caption>
        <thead>
          <tr class="text-muted-foreground text-left text-xs">
            <th scope="col" class="w-16 pb-1 font-medium">Year</th>
            <th scope="col" class="pb-1 font-medium">Decks</th>
            <th scope="col" class="pb-1 text-right font-medium">Median value</th>
          </tr>
        </thead>
        <tbody>
          <tr v-for="row in rows" :key="row.key" class="border-t first:border-t-0">
            <th
              scope="row"
              class="py-1.5 pr-2 text-left font-medium tabular-nums"
              :class="row.key === 'undated' ? 'text-muted-foreground' : ''"
            >
              {{ row.label }}
            </th>
            <td class="py-1.5">
              <div class="flex items-center gap-2">
                <div class="min-w-0 flex-1 sm:max-w-xl">
                  <div
                    class="flex h-3 gap-px overflow-hidden rounded-sm"
                    :style="{ width: `${row.widthPct}%` }"
                    aria-hidden="true"
                    :title="segmentsText(row.segments)"
                  >
                    <div
                      v-for="seg in row.segments"
                      :key="seg.key"
                      class="h-full"
                      :style="{ flexGrow: seg.count, background: seg.color }"
                    />
                  </div>
                </div>
                <span class="w-8 text-right tabular-nums">{{
                  row.deckCount.toLocaleString()
                }}</span>
              </div>
              <span class="sr-only">{{ segmentsText(row.segments) }}</span>
            </td>
            <td class="py-1.5 pl-3 text-right whitespace-nowrap tabular-nums">
              {{ median(row.medianValueUsd) }}
              <span v-if="row.priced < row.deckCount" class="text-muted-foreground block text-xs">
                {{ row.priced.toLocaleString() }} of {{ row.deckCount.toLocaleString() }} priced
              </span>
            </td>
          </tr>
        </tbody>
      </table>
    </template>
  </section>
</template>
