<script setup lang="ts">
import { computed } from 'vue'

// A labelled count per row with a bar scaled to the largest — pod sizes, formats, how games were
// lost. One series in one colour (the first chart token), so the bars read as magnitude, never
// as categories; the count is always printed, so the bar is never the only carrier.
const props = defineProps<{
  rows: { key: string; label: string; count: number }[]
  /** Accessible name for the list. */
  label: string
}>()

const peak = computed(() => Math.max(0, ...props.rows.map((r) => r.count)))
const width = (count: number) => (peak.value > 0 ? `${(count / peak.value) * 100}%` : '0%')
</script>

<template>
  <ul class="space-y-2" :aria-label="label">
    <li
      v-for="row in rows"
      :key="row.key"
      class="grid grid-cols-[minmax(0,10rem)_1fr_auto] items-center gap-3 text-sm"
    >
      <span class="truncate" :title="row.label">{{ row.label }}</span>
      <span class="bg-muted h-2 overflow-hidden rounded-full" aria-hidden="true">
        <span class="bg-chart-1 block h-full rounded-full" :style="{ width: width(row.count) }" />
      </span>
      <span class="text-right font-medium tabular-nums">{{ row.count }}</span>
    </li>
  </ul>
</template>
