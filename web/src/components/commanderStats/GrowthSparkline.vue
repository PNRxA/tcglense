<script setup lang="ts">
import { computed } from 'vue'
import { cumulative } from '@/lib/commanderStats'

// One identity's running total of commanders across the years, as a tiny line — the shape of
// its growth at a glance beside its count. Drawn in the first chart-palette hue (never the
// accent, which the palette must not follow) and decorative: the row's count and the growth
// chart carry the numbers.
const props = defineProps<{ counts: readonly number[] }>()

const WIDTH = 48
const HEIGHT = 18
const points = computed(() => {
  const running = cumulative(props.counts)
  const top = running[running.length - 1] ?? 0
  if (running.length < 2 || top === 0) return null
  const step = WIDTH / (running.length - 1)
  return running
    .map((value, i) => `${(i * step).toFixed(1)},${(HEIGHT - (value / top) * HEIGHT).toFixed(1)}`)
    .join(' ')
})
</script>

<template>
  <svg
    v-if="points"
    :viewBox="`0 -1 ${WIDTH} ${HEIGHT + 2}`"
    class="text-chart-1 h-[18px] w-12 shrink-0 overflow-visible"
    aria-hidden="true"
  >
    <polyline
      :points="points"
      fill="none"
      stroke="currentColor"
      stroke-width="1.5"
      stroke-linejoin="round"
      vector-effect="non-scaling-stroke"
    />
  </svg>
</template>
