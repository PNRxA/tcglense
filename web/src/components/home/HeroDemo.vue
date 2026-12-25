<script setup lang="ts">
import DemoCardTile from '@/components/home/DemoCardTile.vue'

// The hero's mock: part of a set with the copies owned on each card, beside one card's price
// history. Decorative, with made-up values.
</script>

<template>
  <div
    class="bg-muted/40 flex h-full items-center gap-6 overflow-hidden rounded-xl border px-5 py-4 shadow-sm"
  >
    <div class="flex shrink-0 items-center">
      <DemoCardTile class="w-20 -rotate-6" :layers="2" />
      <DemoCardTile class="z-10 -ml-5 w-22" tint :layers="3" :foil="1" />
      <DemoCardTile class="-ml-5 w-20 rotate-6" ghost />
    </div>
    <div class="flex min-w-0 flex-1 flex-col self-stretch">
      <p class="text-muted-foreground text-xs">Price today</p>
      <p class="mt-0.5 text-xl font-semibold tabular-nums">$18.40</p>
      <svg
        viewBox="0 0 128 40"
        class="mt-2 min-h-0 w-full flex-1"
        fill="none"
        preserveAspectRatio="none"
      >
        <polyline
          points="0,33 16,31 32,34 48,27 64,29 80,21 96,23 112,15 128,17"
          stroke="var(--chart-1)"
          stroke-width="2"
          stroke-linecap="round"
          stroke-linejoin="round"
          vector-effect="non-scaling-stroke"
        />
        <polyline
          points="0,20 16,22 32,17 48,15 64,18 80,9 96,12 112,4 128,6"
          stroke="var(--chart-2)"
          stroke-width="2"
          stroke-linecap="round"
          stroke-linejoin="round"
          vector-effect="non-scaling-stroke"
        />
      </svg>
      <p class="text-muted-foreground mt-2 flex items-center gap-3 text-xs">
        <span class="flex items-center gap-1">
          <span class="size-1.5 rounded-full" style="background: var(--chart-1)"></span>
          Regular
        </span>
        <span class="flex items-center gap-1">
          <span class="size-1.5 rounded-full" style="background: var(--chart-2)"></span>
          Foil
        </span>
      </p>
    </div>
  </div>
</template>
