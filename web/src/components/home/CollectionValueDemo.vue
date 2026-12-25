<script setup lang="ts">
import { TrendingUp } from '@lucide/vue'

// Mock of the collection's value and its history, for the signed-out Home. Decorative, with
// made-up values.
const stats = [
  { label: 'Cards', value: '1,284' },
  { label: 'Unique cards', value: '902' },
  { label: 'Sealed products', value: '7' },
]
const line =
  '0,74 40,70 80,72 120,62 160,65 200,54 240,57 280,44 320,47 360,33 400,30 440,20 480,16'
</script>

<template>
  <div class="flex flex-1 flex-col">
    <div class="flex flex-wrap items-center gap-x-3 gap-y-1">
      <span class="text-2xl font-semibold tabular-nums">$2,140.50</span>
      <span class="text-success flex items-center gap-1.5 text-sm font-medium tabular-nums">
        <TrendingUp class="size-4" />
        +$38.20
        <span class="bg-success/15 rounded-md px-1.5 py-0.5 text-xs">+1.8%</span>
      </span>
      <span class="text-muted-foreground text-xs">last 7 days</span>
    </div>
    <svg
      viewBox="0 0 480 90"
      class="mt-3 h-28 w-full flex-1"
      fill="none"
      preserveAspectRatio="none"
    >
      <line
        v-for="y in [15, 40, 65, 89]"
        :key="y"
        x1="0"
        x2="480"
        :y1="y"
        :y2="y"
        stroke="var(--border)"
        vector-effect="non-scaling-stroke"
      />
      <polygon :points="`${line} 480,90 0,90`" fill="var(--chart-1)" fill-opacity="0.12" />
      <polyline
        :points="line"
        stroke="var(--chart-1)"
        stroke-width="2"
        stroke-linecap="round"
        stroke-linejoin="round"
        vector-effect="non-scaling-stroke"
      />
    </svg>
    <dl class="mt-4 flex flex-wrap gap-x-8 gap-y-2">
      <div v-for="stat in stats" :key="stat.label">
        <dt class="text-muted-foreground text-xs">{{ stat.label }}</dt>
        <dd class="font-semibold tabular-nums">{{ stat.value }}</dd>
      </div>
    </dl>
  </div>
</template>
